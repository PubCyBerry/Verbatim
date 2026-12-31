// attention. group 하나가 head 하나의 query LANES개를 맡아 key와 value를 함께 읽는다.
#include "common.hlsli"
#define COUNT numbers[0].x
#define HEADS numbers[0].y
#define HEAD numbers[0].z
#define SCALE asfloat(numbers[0].w)
// 읽는 key의 수, head마다 있는 줄의 수, key 하나를 함께 쓰는 query head의 수.
#define LENGTH numbers[1].x
#define ROOM numbers[1].y
#define SHARE numbers[1].z
// 첫 query의 위치. query는 자기 위치까지만 읽는다. NONE이면 모두 읽는다.
#define POSITION numbers[1].w
#define KEYS numbers[2].x
#define VALUES numbers[2].y
// query가 자기 위치까지 세어 읽는 key의 수의 한도.
#define WINDOW numbers[2].z

#if LANES == 4
typedef float4 Lanes;
#define MOST 1024
#define AT(x, i) x[i]
#else
typedef float Lanes;
#define MOST 6400
#define AT(x, i) x
#endif

// [head][COUNT][HEAD]
ByteAddressBuffer QUERIES : register(t0);
// KEYS와 VALUES에서 시작하는 [head / SHARE][ROOM][HEAD]
ByteAddressBuffer STATE : register(t1);
RWByteAddressBuffer OUT : register(u0);

// 읽는 key의 수의 한도는 gpu/ops.rs의 LONGEST와 같다.
groupshared Lanes weights[MOST];
groupshared float4 queries[128][LANES];
groupshared Lanes parts[64];

// 한꺼번에 읽는 수. 하나씩 읽으면 메모리를 기다리는 시간이 계산하는 시간보다 길다. 더하는 순서는 하나씩 읽을 때와 같다.
#define TOGETHER 8

static const float LOWEST = -3.402823466e38;

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    uint first = group.x * LANES, head = group.y, vectors = HEAD / 4, at, i, k;
    uint rows = head / SHARE * ROOM * HEAD;
    for (k = thread; k < vectors; k += 64) {
        for (i = 0; i < LANES; i++) {
            at = (head * COUNT + min(first + i, COUNT - 1)) * HEAD + k * 4;
            queries[k][i] = asfloat(QUERIES.Load4(at * 4));
        }
    }
    GroupMemoryBarrierWithGroupSync();

    // 어느 query도 읽지 않는 앞의 key는 건너뛴다. 어느 스레드가 맡는지는 key의 자리로만 정해, 함께 계산하는 query의 수가 달라도
    // 더하는 순서가 같다.
    uint start = POSITION == NONE ? 0 : POSITION + 1 - min(POSITION + 1, WINDOW);
    uint mine = start + ((thread - start) & 63);
    Lanes most = LOWEST;
    for (at = mine; at < LENGTH; at += 64) {
        Lanes sum = 0;
        for (k = 0; k < vectors; k += TOGETHER) {
            float4 keys[TOGETHER];
            uint n;
            [unroll] for (n = 0; n < TOGETHER; n++) {
                keys[n] = asfloat(STATE.Load4((KEYS + rows + at * HEAD + min(k + n, vectors - 1) * 4) * 4));
            }
            [unroll] for (n = 0; n < TOGETHER; n++) if (k + n < vectors) {
                [unroll] for (i = 0; i < LANES; i++) AT(sum, i) += dot(queries[k + n][i], keys[n]);
            }
        }
        if (POSITION != NONE) {
            for (i = 0; i < LANES; i++) {
                uint own = POSITION + first + i;
                if (at > own || own - at >= WINDOW) AT(sum, i) = LOWEST;
            }
        }
        weights[at - start] = sum;
        most = max(most, sum);
    }
    parts[thread] = most;
    GroupMemoryBarrierWithGroupSync();
    for (i = 0; i < 64; i++) most = max(most, parts[i]);
    GroupMemoryBarrierWithGroupSync();

    Lanes total = 0;
    for (at = mine; at < LENGTH; at += 64) {
        Lanes weight = weights[at - start];
        for (i = 0; i < LANES; i++) {
            AT(weight, i) = AT(weight, i) == LOWEST ? 0 : exp((AT(weight, i) - AT(most, i)) * SCALE);
        }
        weights[at - start] = weight;
        total += weight;
    }
    parts[thread] = total;
    GroupMemoryBarrierWithGroupSync();
    total = 0;
    for (i = 0; i < 64; i++) total += parts[i];

    for (k = thread; k < vectors; k += 64) {
        float4 mixed[LANES];
        for (i = 0; i < LANES; i++) mixed[i] = 0;
        for (at = start; at < LENGTH; at += TOGETHER) {
            float4 values[TOGETHER];
            uint n;
            [unroll] for (n = 0; n < TOGETHER; n++) {
                values[n] = asfloat(STATE.Load4((VALUES + rows + min(at + n, LENGTH - 1) * HEAD + k * 4) * 4));
            }
            [unroll] for (n = 0; n < TOGETHER; n++) if (at + n < LENGTH) {
                Lanes weight = weights[at + n - start];
                [unroll] for (i = 0; i < LANES; i++) mixed[i] = mad(values[n], AT(weight, i), mixed[i]);
            }
        }
        for (i = 0; i < LANES; i++) if (first + i < COUNT) {
            OUT.Store4((((first + i) * HEADS + head) * HEAD + k * 4) * 4, asuint(mixed[i] / AT(total, i)));
        }
    }
}

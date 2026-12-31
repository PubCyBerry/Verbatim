// attention. group 하나가 head 하나의 query 네 개를 맡아 key와 value를 함께 읽는다.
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

// [head][COUNT][HEAD]
ByteAddressBuffer QUERIES : register(t0);
// KEYS와 VALUES에서 시작하는 [head / SHARE][ROOM][HEAD]
ByteAddressBuffer STATE : register(t1);
RWByteAddressBuffer OUT : register(u0);

// 읽는 key의 수의 한도. gpu/ops.rs의 LONGEST와 같다.
groupshared float4 weights[1024];
groupshared float4 queries[64][4];
groupshared float4 parts[64];

static const float LOWEST = -3.402823466e38;

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    uint first = group.x * 4, head = group.y, vectors = HEAD / 4, at, i, k;
    uint rows = head / SHARE * ROOM * HEAD;
    if (thread < vectors) {
        for (i = 0; i < 4; i++) {
            at = (head * COUNT + min(first + i, COUNT - 1)) * HEAD + thread * 4;
            queries[thread][i] = asfloat(QUERIES.Load4(at * 4));
        }
    }
    GroupMemoryBarrierWithGroupSync();

    float4 most = LOWEST;
    for (at = thread; at < LENGTH; at += 64) {
        float4 sum = 0;
        for (k = 0; k < vectors; k++) {
            float4 key = asfloat(STATE.Load4((KEYS + rows + at * HEAD + k * 4) * 4));
            sum += float4(dot(queries[k][0], key), dot(queries[k][1], key), dot(queries[k][2], key), dot(queries[k][3], key));
        }
        if (POSITION != NONE) {
            for (i = 0; i < 4; i++) if (at > POSITION + first + i) sum[i] = LOWEST;
        }
        weights[at] = sum;
        most = max(most, sum);
    }
    parts[thread] = most;
    GroupMemoryBarrierWithGroupSync();
    for (i = 0; i < 64; i++) most = max(most, parts[i]);
    GroupMemoryBarrierWithGroupSync();

    float4 total = 0;
    for (at = thread; at < LENGTH; at += 64) {
        float4 weight = weights[at];
        for (i = 0; i < 4; i++) weight[i] = weight[i] == LOWEST ? 0 : exp((weight[i] - most[i]) * SCALE);
        weights[at] = weight;
        total += weight;
    }
    parts[thread] = total;
    GroupMemoryBarrierWithGroupSync();
    if (thread >= vectors) return;
    total = 0;
    for (i = 0; i < 64; i++) total += parts[i];

    float4 mixed[4];
    for (i = 0; i < 4; i++) mixed[i] = 0;
    for (at = 0; at < LENGTH; at++) {
        float4 value = asfloat(STATE.Load4((VALUES + rows + at * HEAD + thread * 4) * 4)), weight = weights[at];
        for (i = 0; i < 4; i++) mixed[i] = mad(value, weight[i], mixed[i]);
    }
    for (i = 0; i < 4; i++) if (first + i < COUNT) {
        OUT.Store4((((first + i) * HEADS + head) * HEAD + thread * 4) * 4, asuint(mixed[i] / total[i]));
    }
}

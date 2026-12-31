// 이어 붙인 query나 key, value를 head마다 나눠 OUT[head][줄][HEAD]에 쓴다. 정규화하고 위치만큼 회전할 수도 있다.
// group 하나가 (줄, head) 하나를 맡는다.
#include "common.hlsli"
// X의 한 줄의 폭과, 그 안에서 첫 head가 시작하는 자리.
#define STRIDE numbers[0].x
#define FROM numbers[0].y
#define HEAD numbers[0].z
#define NORM numbers[0].w
#define EPS asfloat(numbers[1].x)
// 첫 줄의 위치. NONE이면 회전하지 않는다.
#define POSITION numbers[1].y
// OUT에서 시작하는 자리, head마다 있는 줄의 수, 첫 줄을 쓸 줄.
#define TO numbers[1].z
#define ROOM numbers[1].w
#define FIRST numbers[2].x

ByteAddressBuffer X : register(t0);
ByteAddressBuffer FLOATS : register(t1);
// [위치][HEAD / 2]의 (cos, sin)
ByteAddressBuffer TURNS : register(t2);
RWByteAddressBuffer OUT : register(u0);

groupshared float parts[64];

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    uint row = group.x, head = group.y, at = thread * 4, half_head = HEAD / 2, i;
    uint from = row * STRIDE + FROM + head * HEAD, to = TO + (head * ROOM + FIRST + row) * HEAD;
    float scale = 1;
    if (NORM != NONE) {
        float sum = 0;
        for (i = at; i < HEAD; i += 256) {
            float4 x = asfloat(X.Load4((from + i) * 4));
            sum += dot(x, x);
        }
        parts[thread] = sum;
        GroupMemoryBarrierWithGroupSync();
        sum = 0;
        for (i = 0; i < 64; i++) sum += parts[i];
        scale = 1.0 / sqrt(sum / HEAD + EPS);
    }
    for (i = at; i < (POSITION == NONE ? HEAD : half_head); i += 256) {
        float4 a = asfloat(X.Load4((from + i) * 4)) * scale;
        if (NORM != NONE) a *= asfloat(FLOATS.Load4((NORM + i) * 4));
        if (POSITION == NONE) {
            OUT.Store4((to + i) * 4, asuint(a));
            continue;
        }
        float4 b = asfloat(X.Load4((from + half_head + i) * 4)) * scale;
        if (NORM != NONE) b *= asfloat(FLOATS.Load4((NORM + half_head + i) * 4));
        uint turn = ((POSITION + row) * half_head + i) * 8;
        float4 turn0 = asfloat(TURNS.Load4(turn)), turn1 = asfloat(TURNS.Load4(turn + 16));
        float4 cosine = float4(turn0.xz, turn1.xz), sine = float4(turn0.yw, turn1.yw);
        OUT.Store4((to + i) * 4, asuint(a * cosine - b * sine));
        OUT.Store4((to + half_head + i) * 4, asuint(b * cosine + a * sine));
    }
}

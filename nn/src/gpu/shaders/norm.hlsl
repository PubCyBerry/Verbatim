// 행마다 제곱의 평균으로 정규화한다. group 하나가 한 행을 맡는다.
#include "common.hlsli"
#define WIDTH numbers[0].x
#define WEIGHT numbers[0].y
#define EPS asfloat(numbers[0].z)
// X에서 읽기 시작하는 줄. OUT에는 처음부터 쓴다.
#define FROM numbers[0].w

ByteAddressBuffer X : register(t0);
ByteAddressBuffer FLOATS : register(t1);
RWByteAddressBuffer OUT : register(u0);

groupshared float parts[64];

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    uint to = group.x * WIDTH, row = to + FROM * WIDTH, i;
    float sum = 0;
    for (i = thread * 4; i < WIDTH; i += 256) {
        float4 x = asfloat(X.Load4((row + i) * 4));
        sum += dot(x, x);
    }
    parts[thread] = sum;
    GroupMemoryBarrierWithGroupSync();
    sum = 0;
    for (i = 0; i < 64; i++) sum += parts[i];
    float scale = 1.0 / sqrt(sum / WIDTH + EPS);
    for (i = thread * 4; i < WIDTH; i += 256) {
        float4 x = asfloat(X.Load4((row + i) * 4)), weight = asfloat(FLOATS.Load4((WEIGHT + i) * 4));
        OUT.Store4((to + i) * 4, asuint(x * scale * weight));
    }
}

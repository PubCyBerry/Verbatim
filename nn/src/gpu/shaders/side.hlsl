// 층마다 따로 더할 값을 만든다. OUT = (정규화한 X + OWN) / sqrt(2). group 하나가 (줄, 층) 하나를 맡는다.
#include "common.hlsli"
#define LAYERS numbers[0].x
#define WIDTH numbers[0].y
#define WEIGHT numbers[0].z
#define EPS asfloat(numbers[0].w)
// 정규화하기 전에 X에 곱하는 값.
#define SCALE asfloat(numbers[1].x)

// 둘 다 [줄][LAYERS][WIDTH]
ByteAddressBuffer X : register(t0);
ByteAddressBuffer FLOATS : register(t1);
ByteAddressBuffer OWN : register(t2);
RWByteAddressBuffer OUT : register(u0);

groupshared float parts[64];

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    uint row = (group.x * LAYERS + group.y) * WIDTH, i;
    float sum = 0;
    for (i = thread * 4; i < WIDTH; i += 256) {
        float4 x = asfloat(X.Load4((row + i) * 4)) * SCALE;
        sum += dot(x, x);
    }
    parts[thread] = sum;
    GroupMemoryBarrierWithGroupSync();
    sum = 0;
    for (i = 0; i < 64; i++) sum += parts[i];
    float scale = 1.0 / sqrt(sum / WIDTH + EPS);
    for (i = thread * 4; i < WIDTH; i += 256) {
        float4 x = asfloat(X.Load4((row + i) * 4)) * SCALE * scale * asfloat(FLOATS.Load4((WEIGHT + i) * 4));
        OUT.Store4((row + i) * 4, asuint((x + asfloat(OWN.Load4((row + i) * 4))) * 0.7071067811865476));
    }
}

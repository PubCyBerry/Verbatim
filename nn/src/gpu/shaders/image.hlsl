// 시간과 주파수를 반으로 줄이는 3 x 3 convolution. 값은 [시간][주파수][channel]이고 범위 밖은 0이다.
// 입력은 channel마다 따로 있거나(MONO가 0) 하나뿐이다.
#include "common.hlsli"
#define FRAMES numbers[0].x
#define BANDS numbers[0].y
#define CHANNELS numbers[0].z
#define WEIGHT numbers[0].w
#define BIAS numbers[1].x
#define MONO numbers[1].y
#define SILU numbers[1].z

ByteAddressBuffer X : register(t0);
ByteAddressBuffer FLOATS : register(t1);
RWByteAddressBuffer OUT : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint channel = id.x * 4 % CHANNELS, band = id.x * 4 / CHANNELS;
    if (band >= BANDS / 2) return;
    float4 sum = asfloat(FLOATS.Load4((BIAS + channel) * 4));
    for (uint tap = 0; tap < 9; tap++) {
        uint row = 2 * id.y + tap / 3 - 1, column = 2 * band + tap % 3 - 1;
        if (row >= FRAMES || column >= BANDS) continue;
        uint at = row * BANDS + column;
        float4 x = MONO ? asfloat(X.Load(at * 4)).xxxx : asfloat(X.Load4((at * CHANNELS + channel) * 4));
        sum = mad(x, asfloat(FLOATS.Load4((WEIGHT + tap * CHANNELS + channel) * 4)), sum);
    }
    OUT.Store4(((id.y * (BANDS / 2) + band) * CHANNELS + channel) * 4, asuint(SILU ? silu(sum) : sum));
}

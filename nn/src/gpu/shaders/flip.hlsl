// [프레임][주파수][channel]을 [프레임][channel][주파수]로 바꾼다.
#include "common.hlsli"
#define BANDS numbers[0].x
#define CHANNELS numbers[0].y

ByteAddressBuffer X : register(t0);
RWByteAddressBuffer OUT : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint width = BANDS * CHANNELS, at = id.x * 4;
    if (at >= width) return;
    uint4 values;
    for (uint i = 0; i < 4; i++) {
        uint band = (at + i) % BANDS, channel = (at + i) / BANDS;
        values[i] = X.Load((id.y * width + band * CHANNELS + channel) * 4);
    }
    OUT.Store4((id.y * width + at) * 4, values);
}

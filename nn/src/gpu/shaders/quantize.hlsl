// 입력을 32개마다 배율 하나로 i8로 바꾸고, 배율과 "합 * 배율"을 적는다. CPU의 quantize와 같은 계산이다.
#include "common.hlsli"
#define FIRST numbers[0].x
#define COUNT numbers[0].y

ByteAddressBuffer X : register(t0);
RWByteAddressBuffer VALUES : register(u0);
RWByteAddressBuffer SCALES : register(u1);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= COUNT) return;
    uint block = FIRST + id.x, k;
    float4 x[8];
    float most = 0;
    for (k = 0; k < 8; k++) {
        x[k] = asfloat(X.Load4(block * 128 + k * 16));
        float4 size = abs(x[k]);
        most = max(most, max(max(size.x, size.y), max(size.z, size.w)));
    }
    float scale = most / 127.0, inverse = scale > 0 ? 1.0 / scale : 0;
    int sum = 0;
    uint words[8];
    for (k = 0; k < 8; k++) {
        int4 value = clamp(int4(round(x[k] * inverse)), -127, 127);
        sum += value.x + value.y + value.z + value.w;
        uint4 bytes = uint4(value & 255) << uint4(0, 8, 16, 24);
        words[k] = bytes.x | bytes.y | bytes.z | bytes.w;
    }
    VALUES.Store4(block * 32, uint4(words[0], words[1], words[2], words[3]));
    VALUES.Store4(block * 32 + 16, uint4(words[4], words[5], words[6], words[7]));
    SCALES.Store2(block * 8, asuint(float2(scale, float(sum) * scale)));
}

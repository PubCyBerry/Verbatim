// 행의 두 절반 가운데 하나를 다른 하나로 조절한다. SWIGLU면 silu(앞) * 뒤, 아니면 앞 * sigmoid(뒤)다.
#include "common.hlsli"
#define WIDTH numbers[0].x
#define BIAS numbers[0].y
#define SWIGLU numbers[0].z

ByteAddressBuffer X : register(t0);
ByteAddressBuffer FLOATS : register(t1);
RWByteAddressBuffer OUT : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint at = id.x * 4, row = id.y;
    if (at >= WIDTH) return;
    uint from = row * 2 * WIDTH + at;
    float4 a = asfloat(X.Load4(from * 4)), b = asfloat(X.Load4((from + WIDTH) * 4));
    if (BIAS != NONE) {
        a += asfloat(FLOATS.Load4((BIAS + at) * 4));
        b += asfloat(FLOATS.Load4((BIAS + WIDTH + at) * 4));
    }
    OUT.Store4((row * WIDTH + at) * 4, asuint(SWIGLU ? silu(a) * b : a * sigmoid(b)));
}

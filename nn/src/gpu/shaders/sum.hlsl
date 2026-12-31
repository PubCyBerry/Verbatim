// OUT = KEEP * OUT + SCALE * f(X + bias). SILU면 f는 silu다.
#include "common.hlsli"
#define WIDTH numbers[0].x
#define BIAS numbers[0].y
#define SCALE asfloat(numbers[0].z)
#define KEEP asfloat(numbers[0].w)
#define SILU numbers[1].x

ByteAddressBuffer X : register(t0);
ByteAddressBuffer FLOATS : register(t1);
RWByteAddressBuffer OUT : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x * 4 >= WIDTH) return;
    uint at = (id.y * WIDTH + id.x * 4) * 4;
    float4 x = asfloat(X.Load4(at));
    if (BIAS != NONE) x += asfloat(FLOATS.Load4((BIAS + id.x * 4) * 4));
    if (SILU) x = silu(x);
    x *= SCALE;
    if (KEEP != 0) x = mad(asfloat(OUT.Load4(at)), KEEP, x);
    OUT.Store4(at, asuint(x));
}

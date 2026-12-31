// OUT[줄][WIDTH] = gelu(X) * SIDE[줄][STRIDE]의 FROM부터.
#include "common.hlsli"
#define WIDTH numbers[0].x
#define STRIDE numbers[0].y
#define FROM numbers[0].z

ByteAddressBuffer X : register(t0);
ByteAddressBuffer SIDE : register(t1);
RWByteAddressBuffer OUT : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint at = id.x * 4;
    if (at >= WIDTH) return;
    uint own = (id.y * WIDTH + at) * 4;
    float4 side = asfloat(SIDE.Load4((id.y * STRIDE + FROM + at) * 4));
    OUT.Store4(own, asuint(gelu(asfloat(X.Load4(own))) * side));
}

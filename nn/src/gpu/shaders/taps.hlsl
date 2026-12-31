// 채널마다 따로 하는 시간 방향 convolution에 bias를 더하고 silu를 구한다. 범위 밖의 프레임은 0이다.
#include "common.hlsli"
#define COUNT numbers[0].x
#define WIDTH numbers[0].y
#define TAPS numbers[0].z
#define BIAS numbers[0].w
#define LENGTH numbers[1].x

ByteAddressBuffer X : register(t0);
ByteAddressBuffer FLOATS : register(t1);
RWByteAddressBuffer OUT : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint at = id.x * 4;
    if (at >= WIDTH) return;
    float4 sum = 0;
    for (uint tap = 0; tap < LENGTH; tap++) {
        // 음수는 큰 수가 되어 범위 밖이 된다.
        uint frame = id.y + tap - LENGTH / 2;
        if (frame >= COUNT) continue;
        float4 weight = asfloat(FLOATS.Load4((TAPS + tap * WIDTH + at) * 4));
        sum = mad(asfloat(X.Load4((frame * WIDTH + at) * 4)), weight, sum);
    }
    OUT.Store4((id.y * WIDTH + at) * 4, asuint(silu(sum + asfloat(FLOATS.Load4((BIAS + at) * 4)))));
}

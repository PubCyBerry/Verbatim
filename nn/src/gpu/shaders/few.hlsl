// 입력이 몇 행뿐일 때의 행렬곱. thread 하나가 출력 하나를 계산한다.
#include "common.hlsli"
#define ROWS numbers[0].x
#define COLS numbers[0].y
#define FIRST numbers[0].z
// 계산할 출력의 시작과 수.
#define FROM numbers[1].x
#define PART numbers[1].y

ByteAddressBuffer WEIGHTS : register(t0);
ByteAddressBuffer SCALES : register(t1);
ByteAddressBuffer X : register(t2);
ByteAddressBuffer X_SCALES : register(t3);
RWByteAddressBuffer OUT : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint row = FROM + id.x, input = FIRST + id.y, blocks = COLS / 32;
    if (id.x >= PART) return;
    float total = 0;
    for (uint block = 0; block < blocks; block++) {
        uint at = row * blocks + block, from = input * blocks + block, k;
        uint4 x0 = X.Load4(from * 32), x1 = X.Load4(from * 32 + 16);
#if FOUR
        uint4 w = WEIGHTS.Load4(at * 16), w0 = w & 0x0f0f0f0f, w1 = (w >> 4) & 0x0f0f0f0f;
#else
        uint4 w0 = WEIGHTS.Load4(at * 32), w1 = WEIGHTS.Load4(at * 32 + 16);
#endif
        int sum = 0;
        [unroll] for (k = 0; k < 4; k++) {
            sum = dot4add_i8packed(w0[k], x0[k], sum);
            sum = dot4add_i8packed(w1[k], x1[k], sum);
        }
        float2 x_scale = asfloat(X_SCALES.Load2(from * 8));
#if FOUR
        float2 scale = halves(SCALES.Load(at * 4));
        total = mad(float(sum), scale.x * x_scale.x, total);
        total = mad(scale.y, x_scale.y, total);
#else
        float scale = halves(SCALES.Load(at / 2 * 4))[at & 1];
        total = mad(float(sum), scale * x_scale.x, total);
#endif
    }
    OUT.Store((input * ROWS + row) * 4, asuint(total));
}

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

// 한꺼번에 읽는 block의 수.
#define TOGETHER 4

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint row = FROM + id.x, input = FIRST + id.y, blocks = COLS / 32;
    if (id.x >= PART) return;
    float total = 0;
    for (uint start = 0; start < blocks; start += TOGETHER) {
        // 한꺼번에 읽고 차례로 더한다. 범위 밖이면 마지막 자리를 읽고 쓰지 않는다.
        uint4 x0[TOGETHER], x1[TOGETHER], w0[TOGETHER], w1[TOGETHER];
        float2 scales[TOGETHER], x_scales[TOGETHER];
        uint n, k;
        [unroll] for (n = 0; n < TOGETHER; n++) {
            uint block = min(start + n, blocks - 1), at = row * blocks + block, from = input * blocks + block;
            x0[n] = X.Load4(from * 32);
            x1[n] = X.Load4(from * 32 + 16);
            x_scales[n] = asfloat(X_SCALES.Load2(from * 8));
#if FOUR
            uint4 w = WEIGHTS.Load4(at * 16);
            w0[n] = w & 0x0f0f0f0f;
            w1[n] = (w >> 4) & 0x0f0f0f0f;
            scales[n] = halves(SCALES.Load(at * 4));
#else
            w0[n] = WEIGHTS.Load4(at * 32);
            w1[n] = WEIGHTS.Load4(at * 32 + 16);
            scales[n] = halves(SCALES.Load(at / 2 * 4))[at & 1];
#endif
        }
        [unroll] for (n = 0; n < TOGETHER; n++) if (start + n < blocks) {
            int sum = 0;
            [unroll] for (k = 0; k < 4; k++) {
                sum = dot4add_i8packed(w0[n][k], x0[n][k], sum);
                sum = dot4add_i8packed(w1[n][k], x1[n][k], sum);
            }
            total = mad(float(sum), scales[n].x * x_scales[n].x, total);
#if FOUR
            total = mad(scales[n].y, x_scales[n].y, total);
#endif
        }
    }
    OUT.Store((input * ROWS + row) * 4, asuint(total));
}

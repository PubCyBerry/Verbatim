// 입력이 여러 행일 때의 행렬곱. group 하나가 출력 32 x 32개를 맡고 thread마다 4 x 4개를 계산한다. 가중치와 입력을 group이
// 함께 쓰는 메모리로 한 번만 읽어, 메모리를 읽는 시간이 곱하는 시간보다 길어지지 않게 한다.
#include "common.hlsli"
#define ROWS numbers[0].x
#define COLS numbers[0].y
#define FIRST numbers[0].z
#define COUNT numbers[0].w
// 계산할 출력의 시작과 수.
#define FROM numbers[1].x
#define PART numbers[1].y

ByteAddressBuffer WEIGHTS : register(t0);
ByteAddressBuffer SCALES : register(t1);
ByteAddressBuffer X : register(t2);
ByteAddressBuffer X_SCALES : register(t3);
RWByteAddressBuffer OUT : register(u0);

// 한 번에 읽는 block의 수.
#define AHEAD 4
#if FOUR
#define WORDS 4
#else
#define WORDS 8
#endif

groupshared uint weights[AHEAD * WORDS * 32];
groupshared uint inputs[AHEAD * 8 * 32];
groupshared float2 scales[AHEAD * 32];
groupshared float2 input_scales[AHEAD * 32];

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    uint blocks = COLS / 32, first_row = FROM + group.x * 32, end = FROM + PART, first_input = group.y * 32;
    uint my_row = thread % 8 * 4, my_input = thread / 8 * 4;
    uint i, r, c, k;
    float4 totals[4];
    for (r = 0; r < 4; r++) totals[r] = 0;

    for (uint start = 0; start < blocks; start += AHEAD) {
        GroupMemoryBarrierWithGroupSync();
        for (i = thread; i < AHEAD * 32; i += 64) {
            uint ahead = i / 32, lane = i % 32;
            uint row = first_row + lane, input = first_input + lane;
            bool inside = start + ahead < blocks;

            uint at = row * blocks + start + ahead;
            uint4 low = 0, high = 0;
            float2 scale = 0;
            if (inside && row < end) {
                low = WEIGHTS.Load4(at * WORDS * 4);
#if FOUR
                scale = halves(SCALES.Load(at * 4));
#else
                high = WEIGHTS.Load4(at * 32 + 16);
                scale.x = halves(SCALES.Load(at / 2 * 4))[at & 1];
#endif
            }
            scales[i] = scale;
            for (k = 0; k < 4; k++) weights[(ahead * WORDS + k) * 32 + lane] = low[k];
#if !FOUR
            for (k = 0; k < 4; k++) weights[(ahead * WORDS + 4 + k) * 32 + lane] = high[k];
#endif

            at = (FIRST + input) * blocks + start + ahead;
            low = high = 0;
            scale = 0;
            if (inside && input < COUNT) {
                low = X.Load4(at * 32);
                high = X.Load4(at * 32 + 16);
                scale = asfloat(X_SCALES.Load2(at * 8));
            }
            input_scales[i] = scale;
            for (k = 0; k < 4; k++) {
                inputs[(ahead * 8 + k) * 32 + lane] = low[k];
                inputs[(ahead * 8 + 4 + k) * 32 + lane] = high[k];
            }
        }
        GroupMemoryBarrierWithGroupSync();

        for (uint ahead = 0; ahead < AHEAD; ahead++) {
            int4 sums[4];
            for (r = 0; r < 4; r++) sums[r] = 0;
            [unroll] for (k = 0; k < WORDS; k++) {
                uint at = (ahead * 8 + k) * 32 + my_input;
                uint x[4] = { inputs[at], inputs[at + 1], inputs[at + 2], inputs[at + 3] };
#if FOUR
                at += 4 * 32;
                uint y[4] = { inputs[at], inputs[at + 1], inputs[at + 2], inputs[at + 3] };
#endif
                [unroll] for (r = 0; r < 4; r++) {
                    uint w = weights[(ahead * WORDS + k) * 32 + my_row + r];
#if FOUR
                    uint high = (w >> 4) & 0x0f0f0f0f;
                    w &= 0x0f0f0f0f;
                    [unroll] for (c = 0; c < 4; c++) sums[r][c] = dot4add_i8packed(high, y[c], sums[r][c]);
#endif
                    [unroll] for (c = 0; c < 4; c++) sums[r][c] = dot4add_i8packed(w, x[c], sums[r][c]);
                }
            }
            float4 by, plus;
            [unroll] for (c = 0; c < 4; c++) {
                float2 scale = input_scales[ahead * 32 + my_input + c];
                by[c] = scale.x;
                plus[c] = scale.y;
            }
            [unroll] for (r = 0; r < 4; r++) {
                float2 scale = scales[ahead * 32 + my_row + r];
                totals[r] = mad(float4(sums[r]), scale.x * by, totals[r]);
#if FOUR
                totals[r] = mad(scale.y, plus, totals[r]);
#endif
            }
        }
    }

    for (r = 0; r < 4; r++) for (c = 0; c < 4; c++) {
        uint row = first_row + my_row + r, input = first_input + my_input + c;
        if (row < end && input < COUNT) OUT.Store(((FIRST + input) * ROWS + row) * 4, asuint(totals[r][c]));
    }
}

// 숫자는 Gpu::run에 넘긴 순서대로 들어 있다.
cbuffer Numbers : register(b0) { uint4 numbers[2]; };

// fp16 두 개를 한 번에 읽는다. 16비트 연산이 없는 장치에서도 된다.
float2 halves(uint word) { return float2(f16tof32(word & 0xffff), f16tof32(word >> 16)); }

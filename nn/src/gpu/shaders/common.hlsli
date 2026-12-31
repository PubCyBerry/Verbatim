// 숫자는 Gpu::run에 넘긴 순서대로 들어 있다.
cbuffer Numbers : register(b0) { uint4 numbers[3]; };

// fp16 두 개를 한 번에 읽는다. 16비트 연산이 없는 장치에서도 된다.
float2 halves(uint word) { return float2(f16tof32(word & 0xffff), f16tof32(word >> 16)); }

// 자리를 나타내는 숫자가 이것이면 그 값을 쓰지 않는다.
static const uint NONE = 0xffffffff;

float4 sigmoid(float4 x) { return 1.0 / (1.0 + exp(-x)); }
float4 silu(float4 x) { return x * sigmoid(x); }
// tanh로 근사한 GELU. 2 * sqrt(2 / pi)를 곱한다.
float4 gelu(float4 x) { return x * sigmoid((x * x * 0.044715 * x + x) * 1.5957691216057308); }

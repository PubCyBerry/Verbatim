// 줄마다 가장 큰 값의 자리. 같은 값이면 앞의 것이다. group 하나가 한 줄을 맡는다.
#include "common.hlsli"
#define WIDTH numbers[0].x

ByteAddressBuffer X : register(t0);
RWByteAddressBuffer OUT : register(u0);

groupshared float values[64];
groupshared uint places[64];

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    uint row = group.x * WIDTH, place = 0, i, k;
    float most = -3.402823466e38;
    for (i = thread * 4; i < WIDTH; i += 256) {
        float4 x = asfloat(X.Load4((row + i) * 4));
        for (k = 0; k < 4; k++) if (x[k] > most) {
            most = x[k];
            place = i + k;
        }
    }
    values[thread] = most;
    places[thread] = place;
    GroupMemoryBarrierWithGroupSync();
    if (thread != 0) return;
    for (i = 1; i < 64; i++) if (values[i] > most || (values[i] == most && places[i] < place)) {
        most = values[i];
        place = places[i];
    }
    OUT.Store(group.x * 4, place);
}

// The program of `order.exe nan` (src/main.rs): what the host makes of values that are no
// number, and of the operations a title's shaders bound them with. The inputs come from
// constants, so that no compiler works the results out. dxc -T cs_6_0 -E main -Fo nan.dxil
// nan.hlsl; ORDERTEST_DXIL names the folder.
cbuffer C : register(b0) { float zero; float one; uint nan_bits; uint spare; };
RWByteAddressBuffer results : register(u0);
[numthreads(1, 1, 1)]
void main() {
    float nan = asfloat(nan_bits);
    float inf = one / zero;
    float v[32];
    v[0] = zero / zero;
    v[1] = nan;
    v[2] = inf;
    v[3] = log2(zero);
    v[4] = max(nan, one);
    v[5] = max(one, nan);
    v[6] = min(nan, one);
    v[7] = min(one, nan);
    v[8] = saturate(nan);
    v[9] = clamp(nan, zero, one);
    v[10] = max(nan, zero);
    v[11] = nan > zero ? 1.0 : 2.0;
    v[12] = nan == nan ? 1.0 : 2.0;
    v[13] = nan != nan ? 1.0 : 2.0;
    v[14] = isnan(nan) ? 1.0 : 2.0;
    v[15] = inf * zero;
    v[16] = inf - inf;
    v[17] = sqrt(-one);
    v[18] = pow(zero, zero);
    v[19] = exp2(log2(zero));
    v[20] = log2(-one);
    v[21] = lerp(nan, one, one);
    v[22] = saturate(inf);
    v[23] = saturate(-inf);
    v[24] = abs(nan);
    v[25] = sin(inf);
    v[26] = one / max(zero, zero);
    v[27] = smoothstep(zero, one, nan);
    v[28] = max(zero / zero, one);
    v[29] = min(max(zero / zero, zero), one);
    v[30] = isinf(inf) ? 1.0 : 2.0;
    v[31] = (float)(int)nan;
    for (uint i = 0; i < 32; i++) results.Store(4 * i, asuint(v[i]));
}

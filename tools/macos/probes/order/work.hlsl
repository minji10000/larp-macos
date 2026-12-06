// The program of `order.exe kill` (src/main.rs), for a compiler that takes a thread-group wait in
// varying flow control (barriers 2 and 3): dxc -T cs_6_0 -E work -Fo work.dxil work.hlsl, then
// ORDERTEST_DXIL=<folder of work.dxil>. D3DCompile refuses those two (X4026) and gets the program
// without them.
cbuffer C : register(b0) { uint loops; uint barriers; };
RWStructuredBuffer<uint> dst : register(u0);
groupshared uint held[64];
[numthreads(64, 1, 1)]
void work(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint x = id.x;
    for (uint i = 0; i < loops; i++) x = x * 1664525u + 1013904223u;
    // (2: a quarter of the group's threads leave before the wait, 3: inside a branch only
    // three quarters take, as a console program's ended lanes and its per-lane branches do)
    if (barriers == 2 && gi >= 48) return;
    if (barriers == 3 && gi >= 48) {
        dst[16 + (id.x & 1023)] = x;
    } else if (barriers != 0) {
        held[gi] = x;
        GroupMemoryBarrierWithGroupSync();
        uint y = held[63 - gi];
        for (uint j = 0; j < loops; j++) y = y * 1664525u + 1013904223u;
        held[gi] = y;
        GroupMemoryBarrierWithGroupSync();
        x = held[(gi + 1) & 63];
    }
    dst[16 + (id.x & 1023)] = x;
    if (id.x == 0) { uint was; InterlockedAdd(dst[0], 1u, was); }
}

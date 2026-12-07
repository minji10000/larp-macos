// The program of `order.exe rays` (src/main.rs): every thread asks one ray of the structure in
// a view slot of the heap, and counts whether it hit. `kind` picks the ray: 0 a plain one that
// hits the first triangle; the others are rays D3D12 leaves undefined, or that a title's
// arithmetic on missing data makes (10: each thread its own kind, so they share a wave with
// plain ones). dxc -T cs_6_6 -E rays -Fo rays.dxil rays.hlsl, then
// ORDERTEST_DXIL=<folder of rays.dxil>.
cbuffer C : register(b0) { uint slot; uint kind; uint not_a_number; uint infinity; uint below_low; uint below_high; uint mask; uint most; };
RWStructuredBuffer<uint> dst : register(u0);
RWByteAddressBuffer made : register(u1);

// One instance description written by the card, as the layer's own pass writes a top level's
// (dxc -T cs_6_6 -E instances -Fo instances.dxil rays.hlsl): at the origin, with the mask and
// the bottom level's address of the constants.
[numthreads(1, 1, 1)]
void instances(uint3 id : SV_DispatchThreadID) {
    made.Store4(0, asuint(float4(1.0, 0.0, 0.0, 0.0)));
    made.Store4(16, asuint(float4(0.0, 1.0, 0.0, 0.0)));
    made.Store4(32, asuint(float4(0.0, 0.0, 1.0, 0.0)));
    made.Store4(48, uint4(mask << 24, 0u, below_low, below_high));
}

[numthreads(64, 1, 1)]
void rays(uint3 id : SV_DispatchThreadID) {
    RaytracingAccelerationStructure scene = ResourceDescriptorHeap[slot];
    // (from the constants, so that the compiler folds nothing of them)
    float nan = asfloat(not_a_number);
    float inf = asfloat(infinity);
    RayDesc ray;
    ray.Origin = float3(0.2 + (id.x & 7) * 0.01, 0.2, -1.0);
    ray.Direction = float3(0.0, 0.0, 1.0);
    ray.TMin = 0.0;
    ray.TMax = 100.0;
    // (the ray's kind in the low byte, its flags above it)
    uint flags = kind >> 8;
    uint k = (kind & 0xFF) == 10 ? id.x % 10 : (kind & 0xFF);
    if (k == 1) ray.Origin = float3(nan, nan, nan);
    if (k == 2) ray.Origin = float3(inf, -inf, inf);
    if (k == 3) ray.Direction = float3(0.0, 0.0, 0.0);
    if (k == 4) { ray.TMin = 10.0; ray.TMax = 1.0; }
    if (k == 5) ray.TMin = -5.0;
    if (k == 6) { ray.Origin = float3(1e30, 1e30, -1e30); ray.Direction = float3(1e-30, 0.0, 1e-30); }
    if (k == 7) ray.Direction = float3(nan, nan, nan);
    if (k == 8) ray.TMax = inf;
    if (k == 9) { ray.TMin = nan; ray.TMax = nan; }
    RayQuery<RAY_FLAG_NONE> q;
    q.TraceRayInline(scene, flags, 0xFF, ray);
    // A title's loop goes on for as long as the query has a candidate, and commits none of
    // them here: how many passes that is (`most` ends it), for the longest ray and for how many
    // rays `most` was what ended it.
    // (`mask` above its low byte, for this program: the candidate the loop commits, counted
    // from 1, 0 for none; and bit 24, whether it ends the query after its commit, as the
    // title's shadow programs do.)
    uint commit_at = (mask >> 8) & 0xFFFF;
    bool then_abort = ((mask >> 24) & 1u) != 0u;
    uint steps = 0;
    while (steps < most && q.Proceed()) {
        steps++;
        if (commit_at != 0u && steps == commit_at && q.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE) {
            q.CommitNonOpaqueTriangleHit();
            if (then_abort) q.Abort();
        }
    }
    uint hit = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT ? 1u : 0u;
    uint was;
    InterlockedAdd(dst[hit], 1u, was);
    InterlockedMax(dst[2], steps);
    if (steps >= most) InterlockedAdd(dst[3], 1u, was);
}

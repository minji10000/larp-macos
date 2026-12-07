// Every ray misses (LARP_RT_MISS, apps/larp/build.rs): a stand-in for RayQuery whose walk has no
// candidate and commits nothing. The build puts this ahead of a replacement's source, names it
// wherever the source names a RayQuery, and leaves the counters' adds out: what is left reads no
// structure, no instance array, no copy of positions and no counter, and runs on a host without
// ray tracing. The code after a query finds a miss, as the source's own handling of one has it.
struct LarpMissQuery
{
    void LarpMissTrace() {}
    bool Proceed() { return false; }
    void Abort() {}
    void CommitNonOpaqueTriangleHit() {}
    uint CandidateType() { return 0u; }
    uint CandidateGeometryIndex() { return 0u; }
    uint CandidateInstanceContributionToHitGroupIndex() { return 0u; }
    uint CandidateInstanceID() { return 0u; }
    uint CandidatePrimitiveIndex() { return 0u; }
    float2 CandidateTriangleBarycentrics() { return float2(0.0f, 0.0f); }
    bool CandidateTriangleFrontFace() { return false; }
    float CandidateTriangleRayT() { return 0.0f; }
    uint CommittedStatus() { return 0u; }
    uint CommittedGeometryIndex() { return 0u; }
    uint CommittedInstanceContributionToHitGroupIndex() { return 0u; }
    uint CommittedInstanceID() { return 0u; }
    uint CommittedInstanceIndex() { return 0u; }
    float3x4 CommittedObjectToWorld3x4() { return (float3x4)0; }
    uint CommittedPrimitiveIndex() { return 0u; }
    float CommittedRayT() { return 0.0f; }
    float2 CommittedTriangleBarycentrics() { return float2(0.0f, 0.0f); }
    bool CommittedTriangleFrontFace() { return false; }
};
#define TraceRayInline(scene, flags, mask, ray) LarpMissTrace()

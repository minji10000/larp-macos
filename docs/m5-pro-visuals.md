# M5 Pro visual investigation — December 8, 2026

## Evidence from this Mac

The installed runner was `b15508b`. Its launcher log explicitly reported
`D3DM_SUPPORT_DXR=0`, tier 0.0, indirect-light substitution and reflection
rays answered as misses. The user reported very dark scenes, blue-tinted
lighting and glass that looked flat instead of transparent/reflective.
Those symptoms are consistent with this approximate rendering path, but
that does not prove it causes every artifact.

The same run recorded 333 D3DMetal graphics-pipeline compilation failures
with PSOs marked as no-ops. It also reported periods around 17–29 FPS in
the world with the GPU frequently near full utilization. These are samples
from changing scenes, not a controlled benchmark or a before/after claim.
The log's large Wine process-memory figure is not a reliable measurement
of this Mac's physical RAM usage.

## Focused change

The balanced profile now defaults to host RT at the same 1080p/MetalFX
Quality output. RT-off remains an explicit performance choice, with its
visual cost printed at startup. The Mac menu's saved RT choice is honored
and the launcher no longer incorrectly marks its own RT default as an
immutable user override. No shader cache or save is deleted.

This enables existing traced-lighting code. It is not a new RT implementation,
a glass shader fix, or a claim that all cutscene problems are solved.

## Cross-runner review

| Candidate | Evidence / current disposition |
|---|---|
| Wave32 glass banding fix, LarpCity #2257 | Already merged in this tree (`92a4c6b`, implementation `00779b8`). It addresses wave32 programs on 64-lane hosts; adding it again cannot fix this Apple's 32-lane host. |
| SSR reflection rounding fix, LarpCity #3251 | Already present as `9b3d8db`. Do not duplicate it or claim a new port. |
| VIctory ambient-light substitute | Already present in `crates/larp-gpu/src/ambient.rs`, with attribution and Mac gating. It is an approximation, not equivalent traced lighting. |
| Fence polling, queue renewal and mesh-output pruning | Already present in the macOS branch; see `macos.md` sections 4.14–4.16 and 4.21. |
| MacBox non-provoking vertex interpolation | Inspected `gdk-shader/src/emit/deltas.rs`, its lowering and GPU pipeline integration at `0xjohnnydev/macbox-gdk` commit `5558f452863eea089135e6c44b7b48276bd9e561`. It adds a geometry stage for triangle vertex pipelines; the donor refuses mesh pipelines and rectangle combinations and rejects 16-bit cases. LARP's newer lowering also handles computed interpolation weights and has its own rectangle geometry stage. Copying this file alone is not compatible. |

The interpolation workaround is relevant because LARP's own `macos.md`
section 7.4 documents D3DMetal turning `GetAttributeAtVertex` pipelines into
no-ops. The current log does not identify the failed shader hashes or prove
that all 333 failures are that operation. A port must preserve interpolation
semantics, mesh/rectangle behavior, and native Windows output, register its
source in the translation-cache key, and be tested on the affected passes.
No unverified geometry/shader substitution is enabled by this change.

Upstream references inspected:
- https://github.com/larpcity/larp/issues/2714
- https://github.com/larpcity/larp/issues/2704
- https://github.com/larpcity/larp/releases
- https://github.com/0xjohnnydev/macbox-gdk

## Next comparison

1. Keep 1080p, MetalFX Quality, full textures and frame generation off.
2. Set `D3DM_SUPPORT_DXR=1` in the installed original adapter, or use this
   revision with no explicit override and no saved RT-off preference.
3. Restart; verify tier 1.1 and successful host RT initialization in the log.
4. Compare the same scene, camera and lighting/time of day. Record glass,
   indirect lighting, color tint, FPS and any GPU errors separately.
5. If tint/ghosting remains, compare `LARP_UPSCALER=off` in a separate run.
   That changes the scaling path and may also change render resolution;
   treat it as diagnosis, not a fair performance comparison.

Correct RT does not resolve fragment-compiler no-ops. Remaining artifacts
need a shader/pipeline capture before selecting a compatible port. Neither
raising brightness nor skipping the cutscene is a rendering fix.

# M5 Pro update — December 9, 2026

Targeted update, not a full LarpCity 1.3.x upgrade. GitHub was checked at
`b15508b`; this local base also carries `c1cc626`, the later RT preference
fix. Gameplay gains on this M5 Pro have not been measured.

## Changes relative to the published fork

1. Carry forward `c1cc626`: balanced defaults to host RT, validates the Wine
   loader signature, honors the saved Mac RT preference and keeps that menu
   row editable unless `D3DM_SUPPORT_DXR` is explicitly set.
2. Backport aptenstudio's [LarpCity #4434](https://github.com/larpcity/larp/pull/4434),
   source `5d9f1e5839017467922d70f59b0caaa0020428bf`, GPL-3.0-or-later.
   Look ahead at most 256 queued graphics pipelines to avoid overlapping
   first compilation of shared shaders. Requested/compute priority and
   progress fallback stay intact. Worker exit releases bookkeeping.
   Add a pointer-alignment assertion and worker-exit regression test.
   Upstream measured 14% less process CPU in a cold NVIDIA offline replay,
   not 14% higher FPS. Mac benefit is unmeasured; this targets cold compilation,
   with no demonstrated warm-gameplay improvement.
3. Add standalone `--console series-s|series-x` selection. The launcher's
   console choice still passes through unchanged; conflicting sources fail
   before launch. Series S is an existing profile of the same executable.
4. Add `rt-performance`: 1664×936 output, MetalFX Balanced, RT on, full
   textures, generated frames off. Lower pixel count trades sharpness for
   less rendering work; it is a candidate, not a benchmark result.
5. Add Americas adapter preset selection with `M5_PRO_PRESET`. Explicit
   `LARP_*` overrides still win. Saved RT preferences still override the
   preset; use `D3DM_SUPPORT_DXR=1` for an RT-on comparison.
6. Add tests for shader scheduling, worker cleanup, standalone console
   forwarding and conflicting console choices. Link this report from README.

No game assets, binaries, saves or runtime libraries are committed. No save
or cache is deleted. Shader translation and native Windows PSO blob keys are
unchanged (Cache: NONE for these changes).

## Upstream and runner review

| Candidate | Finding / decision |
|---|---|
| CNF / LarpCity 1.2 | Already includes the 1.2.0 batch (`d069ca9`), 1.2.4 merge (`e8ab3cf`) and later fixes. The TikTok version name does not establish another missing patch. |
| Archive reads, #3951 | Already present as `447b9cb`; not added again. Windows NVMe results do not establish a Mac gain; Wine can fall back when drive capabilities cannot be queried. |
| Cold shader work, #4434 | Backported with tests. No warm-gameplay FPS claim. |
| Descriptor sweep, #3986 | Inspected but not ported. Changes retirement/locking behavior; needs complete integration and runtime validation. |
| Latest Mac upstream `daf897f6` | Inspected, not merged. Its source ZIP download was blocked by the browser. |
| Series S | Existing support. Upstream Mac results vary by workload; test the same scene here. |
| MacBox GDK / srt54558 fork | Different direct-Metal renderer, not a drop-in shader patch. No matched M5 Pro comparison obtained. |
| 3r1-MetalBridge | Its README reports a contributor M5 Pro sample but says fresh builds are unverified because a pinned dependency was unavailable. Not enough evidence to replace this runner. |

Sources inspected:

- https://github.com/larpcity/larp/releases
- https://github.com/larpcity/larp/pull/4434
- https://github.com/larpcity/larp/pull/3951
- https://github.com/larpcity/larp/pull/3986
- https://github.com/baghdady92usa/larp-macos/blob/macos/docs/macos.md
- https://github.com/0xjohnnydev/macbox-gdk
- https://github.com/srt54558/macbox-gdk
- https://github.com/fabriziodee/3r1-MetalBridge

## Compare the profiles

After installing this revision in Americas Launcher, select Series S and
add these environment variables in Launch Options:

```text
M5_PRO_PRESET=rt-performance
D3DM_SUPPORT_DXR=1
```

Or from this checkout:

```sh
D3DM_SUPPORT_DXR=1 python3 tools/macos/m5-pro.py --preset rt-performance --console series-s
```

Compare Series X with the identical preset, scene, camera, time of day and
warm cache. Keep generated frames off and the game unobscured. Record frame
times, hitches, visuals and crashes. An FPS cap is not measured FPS. The
launcher's VIctory benchmark button is incompatible with LARP.

Return to `M5_PRO_PRESET=balanced` (or remove it) for 1080p/MetalFX Quality.
Remove explicit overrides to let the saved RT menu choice apply.

## Validation and publication

- Release build: passed, Windows GNU LLVM target, pinned Rust 1.98.1, offline/locked.
- Python adapter tests: 12 passed.
- GPU library test executable, including the new regressions: compiled.
- Full workspace check with diagnostics enabled: passed, offline/locked.
- GPU test execution: blocked before tests started because the sandbox denied
  Wine's server socket (`wineserver: bind: Operation not permitted`). Compiling
  the tests is not a runtime test pass.
- Shell syntax, diff whitespace and Series S/RT-performance signed-loader dry run: passed.
- Gameplay, cold-load timing and crash stability: not measured.

Publication from this session is blocked by terminal GitHub DNS/network access;
browser control also became unavailable. No successful remote push is claimed.

The built executable is local to this checkout. The installed runner is not
overwritten. `Publish-Update.command` pushes committed source to this fork's
`macos` branch without force and refuses divergent remote history. It needs
working GitHub network access and authentication. Signing into the browser
alone does not authenticate command-line Git.

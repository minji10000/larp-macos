# M5 Pro candidate configuration — not yet benchmarked

Hardware read directly from this Mac: MacBook Pro `Mac17,9`, Apple M5 Pro,
18 CPU cores (reported as 6 Super + 12 Performance), 20 GPU cores, 48 GB
unified memory; macOS 27.2, build 26B123. Display resolution and refresh
rate were not exposed by the system_profiler response.

Source base: `7ff7ed122c4c1744cb878862f0f292ca2b056a7e`, with the launcher
adapter published to `minji10000/larp-macos` as `b15508b`. The original
adapter forced host RT off. This revision changes the balanced default to
RT on and lets the saved F10 Mac-menu choice override that default.

## Launch candidates

From the extracted checkout:

```sh
python3 tools/macos/m5-pro.py --dry-run
python3 tools/macos/m5-pro.py
```

The wrapper can read the game executable location from Americas Launcher's
configuration, or accepts an explicit executable path as its positional
argument. It borrows the existing MacBox Wine runtime without modifying it,
and uses a separate `~/Library/Application Support/larp-m5-pro` state
directory. Existing saves are not imported or overwritten. `--state-dir`
can select another dedicated directory outside the checkout. It does not
change Americas Launcher's configuration or your Mac's power settings.

| `--preset` | Output | MetalFX mode | Host ray tracing |
|---|---|---|---|
| `balanced` (default) | 1920×1080 | Quality, approximately 1280×720 input | On, signed loader required |
| `rt-performance` | 1664×936 | Balanced | On, signed loader required |
| `performance` | 1920×1080 | Balanced, approximately 1114×626 input | Off |
| `fidelity` | 2560×1440 | Quality, approximately 1707×960 input | On, signed loader required |

The performance profile uses upstream's ambient lighting substitute: indirect
lighting and reflections lose fidelity. RT is an experimental comparison, not
a promise of stability or playable performance. All candidates keep full
texture detail, disable generated frames, and use a 60 FPS game cap. The cap
is a target, not an expected result. Full pipeline residency stays disabled
because upstream recommends at least 64 GB for it; drawn-pipeline retention
stays enabled. Compilation/decompression workers retain upstream's adaptive
defaults. Caller-provided environment values override the presets for A/B tests.
For host RT, precedence is explicit `D3DM_SUPPORT_DXR`, then a saved
`mac_ray_tracing` choice in the single title's `menu_style.ini`, then the
profile. If there are multiple titles, the wrapper does not guess which
title's preference to use. Defaults remain changeable in F10 > Mac; an
explicit environment override intentionally locks that row. Changing host
RT requires restarting the game. `LARP_ALLOW_NO_RT` follows the final choice
unless explicitly overridden. No preference file is rewritten.

`dlss` here selects D3DMetal's MetalFX bridge, not NVIDIA DLSS hardware.
No shader rewrites, new native Metal backend, or measured engine optimization
has been made. Upstream already enables thin LTO in release builds and has
Mac-specific allocator and shader-compilation behavior.

## Build and validation status

The installed toolchain includes Rust 1.98.1 and the Windows GNU LLVM
target, LLVM/LLD, MinGW, and a signed CrossOver Wine loader with D3DMetal.
The native helper compilation completed during environment setup.
The user fetched the missing dependencies in Terminal. The release build
and diagnostics-feature workspace check now pass. Wine execution is blocked
inside the coding session (`wineserver: bind: Operation not permitted`).
The original dependencies error is resolved.

With network access, fetch dependencies before building:

```sh
PATH="/opt/homebrew/opt/rustup/bin:$PATH" cargo fetch --locked --target x86_64-pc-windows-gnullvm
```

The new `setup.sh` finds an installed Microsoft HLSL compiler matching
upstream's SHA-256, or invokes upstream's verified download script. This Mac
already had a matching copy in its Steam bottle; it was copied into the
isolated runtime without modifying that bottle.

The original six Python adapter tests, launcher dry runs, shell syntax checks,
real setup entry point, release build, and diagnostics check passed. On
December 8, 2026 the user's normal Terminal completed 1,143 Rust tests with
zero failures (50 ignored), and the Wine/Rosetta stand-in smoke test passed.
This profile revision passes ten Python tests and an actual signed-loader
dry run; it changes no Rust or shader code. These are not visual acceptance
tests. The user reported dark scenes, tinted lighting and incorrect glass
on the original RT-off profile. See [visual investigation](m5-pro-visuals.md).
See [Americas Launcher integration](americas-launcher.md) for installation
and the validation command to run in Terminal. No FPS increase is claimed.

Once built, compare the same save, camera, time of day, and warm-cache state
across the presets, with generated frames off. Include hitches and inspect
moving foliage, reflections, shadows, and distant detail. Upstream's
`bench.sh` reports periodic averages and excludes intervals above 200 ms;
its median is not a per-frame p99 or a 1% low and must not be labeled one.

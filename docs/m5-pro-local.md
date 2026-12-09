# M5 Pro candidate configuration — not yet benchmarked

Hardware read directly from this Mac: MacBook Pro `Mac17,9`, Apple M5 Pro,
18 CPU cores (reported as 6 Super + 12 Performance), 20 GPU cores, 48 GB
unified memory; macOS 27.2, build 26B123. Display resolution and refresh
rate were not exposed by the system_profiler response.

Source: the local `larp-macos-macos.zip` archive, whose Git archive comment
is `7ff7ed122c4c1744cb878862f0f292ca2b056a7e`. Its identity with the current
head of `https://github.com/minji10000/larp-macos` has NOT been verified.
GitHub and crates.io DNS were inaccessible from the execution session.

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
| `balanced` (default) | 1920×1080 | Quality, approximately 1280×720 input | Off |
| `performance` | 1920×1080 | Balanced, approximately 1114×626 input | Off |
| `fidelity` | 2560×1440 | Quality, approximately 1707×960 input | On, signed loader required |

The first two use upstream's ambient lighting substitute: indirect lighting
and reflections lose fidelity. Fidelity is an experimental comparison, not
a promise of stability or playable performance. All candidates keep full
texture detail, disable generated frames, and use a 60 FPS game cap. The cap
is a target, not an expected result. Full pipeline residency stays disabled
because upstream recommends at least 64 GB for it; drawn-pipeline retention
stays enabled. Compilation/decompression workers retain upstream's adaptive
defaults. Caller-provided environment values override the presets for A/B tests.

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

Six Python adapter tests, launcher dry runs, shell syntax checks, the real
setup entry point, release build, and diagnostics check pass. All Windows
test binaries compiled; their execution and the smoke test were blocked by
Wine's socket restriction. Gameplay performance and visuals remain untested.
See [Americas Launcher integration](americas-launcher.md) for installation
and the validation command to run in Terminal. No FPS increase is claimed.

Once built, compare the same save, camera, time of day, and warm-cache state
across the presets, with generated frames off. Include hitches and inspect
moving foliage, reflections, shadows, and distant detail. Upstream's
`bench.sh` reports periodic averages and excludes intervals above 200 ms;
its median is not a per-frame p99 or a 1% low and must not be labeled one.

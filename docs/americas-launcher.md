# Americas Launcher adapter for this M5 Pro

This branch adds the entry points used by Americas Launcher for macOS
**2.0.16**. The contract was read from the installed app's
`Contents/MacOS/Data/runners.mac.json`, not inferred from its Windows version.

| Launcher expects | Adapter supplies |
|---|---|
| `./setup.sh` | Builds LARP using the pinned Rust toolchain and existing Wine/GPTK |
| `target/x86_64-pc-windows-gnullvm/release/victory.exe` | Relative symlink to the real `larp.exe` build |
| `tools/macos/victory.sh run --execute <gameExe>` | Forwards the argument vector through the M5 Pro profile to `larp.sh` |
| `target/wine-cx` | Link to the existing compatible Wine runtime |
| `target/wineprefix-play` | Link to the separate runtime prefix outside the source tree |

The runner remains LARP; the executable alias satisfies the launcher's
installed-file check. No executable, Apple runtime, game file, or game save
is included in the source package or Git patch.

## Install from GitHub

The adapter must be committed to the **default branch** of your fork before
the repository URL works. Merely downloading this package does not update
GitHub. The companion `Publish-Larp-Changes.command` can clone your fork,
apply the additions, run the local adapter tests, commit, and push without
force. It needs network access and Git authentication; signing into a web
browser does not necessarily authenticate command-line Git.

After a successful publish, paste this into Settings > Custom Runners:

`https://github.com/minji10000/larp-macos`

Choose **Install / Update**. For the default profile choose **Series X** in
the launcher (its initial custom-runner default is Series S), then **Launch
Game**. Both console choices are passed through unchanged; neither is silently
overridden. Keep the existing MacBox installation: its Wine/GPTK runtime is
reused. A fresh machine without one needs a compatible runtime installed
first, or an explicit `WINE=/path/to/wine` for setup.

## Settings

Default: 1920×1080 output, MetalFX Quality, full textures, 60 FPS cap,
generated frames off, host ray tracing off, selective pipeline retention.
These are candidates, not measured optimal settings. Ray tracing off uses
upstream's ambient substitute and loses lighting/reflection fidelity.

Use the launcher's **Launch Options environment variables** with `LARP_*`
names to override settings, e.g. `LARP_UPSCALER_SCALE=balanced` for lower
internal resolution. `LARP_UPSCALER=dlss` selects Apple's MetalFX bridge on
this runtime. `D3DM_SUPPORT_DXR=1` opts into expensive, experimental ray
tracing and requires a valid signed Wine loader.

Limitations of the VIctory-oriented launcher UI:

- Its **Benchmark** button uses an incompatible VIctory protocol. The
  adapter rejects it before starting a game; use upstream `bench.sh` for
  periodic statistics, or the in-game performance panel for frame pacing.
- Its **Upscaler** selector uses `VICTORY_UPSCALER`; it does not configure
  LARP. Use `LARP_UPSCALER` and `LARP_UPSCALER_SCALE` in Launch Options.
- Its **Save** page expects VIctory's directory layout. LARP data is in
  `LARP_MACOS_HOME/data` (normally `~/Library/Application Support/larp-m5-pro/data`).
  Existing MacBox saves are neither imported nor overwritten.

## Validation on this Mac

Verified hardware: M5 Pro, 18 CPU cores, 20 GPU cores, 48 GB memory, macOS
27.2. The release build and diagnostics-feature workspace check passed.
The real setup entry point completed and created the expected aliases.
Six Python tests passed, including argument quoting, console forwarding,
state isolation, override precedence, and rejecting the incompatible
benchmark. Shell syntax checks passed.

All Windows workspace test binaries compiled. Execution of all 16 test
targets, and the startup smoke test, was blocked by the coding session's
`wineserver: bind: Operation not permitted` restriction. No gameplay or FPS
gain has been measured. Full app UI integration is not yet verified.

Run `tools/macos/Validate-Mac.command` from Terminal outside that session
to run Wine tests and the smoke test. It writes a timestamped log under
the isolated runtime's `logs` folder. A successful validation is still not
a gameplay benchmark.

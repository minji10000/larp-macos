#!/usr/bin/env python3
"""Candidate M5 Pro / 48 GB settings. No measured speedup is claimed."""
import argparse
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys


PRESETS = {
    "balanced": ("1920x1080", "quality", "0"),
    "performance": ("1920x1080", "balanced", "0"),
    "fidelity": ("2560x1440", "quality", "1"),
}


def settings(preset):
    resolution, scale, rays = PRESETS[preset]
    return {
        "LARP_RESOLUTION": resolution,
        "LARP_UPSCALER": "dlss",  # D3DMetal bridges this to MetalFX.
        "LARP_UPSCALER_SCALE": scale,
        "LARP_TEXTURE_DETAIL": "full",
        "LARP_FRAME_GENERATION": "off",
        "LARP_FRAME_RATE": "60",
        "LARP_KEEP_GRAPHICS_PIPELINES": "0",  # Upstream reserves this for 64+ GB.
        "LARP_KEEP_DRAWN_PIPELINES": "1",
        "D3DM_SUPPORT_DXR": rays,
        "D3DM_ENABLE_METALFX": "1",
        "LARP_ALLOW_NO_RT": "1" if rays == "0" else "0",
        "LARP_DIAGNOSTICS": "0",
    }


def find_wine(root, state, home, explicit=None):
    candidates = [Path(explicit)] if explicit else [
        state / "wine-cx/bin/wine",
        root / "target/wine-cx/bin/wine",
        home / "Library/Caches/macbox-gdk/target/wine-cx/bin/wine",
        home / "Library/Caches/victory-macos/target/wine-cx/bin/wine",
    ]
    for wine in candidates:
        if os.access(wine, os.X_OK):
            return wine.resolve()
    raise ValueError("No compatible Wine found. Supply --wine /path/to/wine.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("title", nargs="?", type=Path, help="Game executable; otherwise read Americas Launcher's GameExe")
    parser.add_argument("--preset", choices=PRESETS, default="balanced")
    parser.add_argument("--wine", type=Path)
    parser.add_argument("--state-dir", type=Path, help="Dedicated runtime directory outside the source tree")
    parser.add_argument("--dry-run", action="store_true", help="Check paths and print settings without building or launching")
    parser.add_argument("--launcher-args", nargs=argparse.REMAINDER, help="Forward Americas Launcher's argument vector unchanged")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    home = Path.home()
    installed_prefix = root / "target/wineprefix-play"
    default_state = installed_prefix.resolve().parent if installed_prefix.is_symlink() else home / "Library/Application Support/larp-m5-pro"
    state = (args.state_dir or Path(os.environ.get("LARP_MACOS_HOME", default_state))).expanduser().resolve()
    if state == root or root in state.parents:
        raise ValueError("The runtime directory must be outside the source tree.")
    if args.launcher_args is not None:
        if args.title is not None or not args.launcher_args:
            raise ValueError("--launcher-args needs the launcher's arguments and cannot be combined with a title argument.")
        if any(os.environ.get(key) for key in ("VICTORY_BENCH_OUT", "VICTORY_BENCH_EXIT_FRAMES")):
            raise ValueError("Americas Launcher's VIctory benchmark is not supported by LARP. Use LARP's tools/macos/bench.sh instead.")
        run_args = args.launcher_args
    else:
        title = args.title
        if title is None:
            config = home / "Library/Application Support/AmericasLauncher/config.json"
            value = json.loads(config.read_text()).get("GameExe")
            if not value:
                raise ValueError("Pass the game executable: Americas Launcher has no GameExe configured.")
            title = Path(value)
        title = title.expanduser().resolve()
        if not title.is_file():
            raise ValueError(f"Game executable does not exist: {title}")
        run_args = ["run", str(title), "--execute", "--console", "series-x"]
    wine = find_wine(root, state, home, args.wine or os.environ.get("WINE"))
    lib = wine.parent.parent / "lib"
    for needed in [lib / "external/D3DMetal.framework", lib / "wine/x86_64-windows/nvngx-on-metalfx.dll"]:
        if not needed.exists():
            raise ValueError(f"Required D3DMetal/MetalFX component missing: {needed}")
    env = os.environ.copy()
    # Explicit caller overrides remain available for controlled A/B runs.
    selected = {key: env.get(key, value) for key, value in settings(args.preset).items()}
    if selected["D3DM_SUPPORT_DXR"] != "0":
        loader = lib / "wine/x86_64-unix/wine"
        checked = subprocess.run(["/usr/bin/codesign", "--verify", str(loader)], capture_output=True)
        if checked.returncode:
            raise ValueError("Fidelity requires a valid signed Wine loader. Use upstream own-wine.sh on a separate copy first.")
    selected.update(WINE=str(wine), LARP_MACOS_HOME=str(state), WINEPREFIX=str(state / "wineprefix"))
    # Do not inherit another runner's cache/save paths into the isolated run.
    for key in ("LARP_CACHE_DIR", "LARP_DATA_DIR"):
        env.pop(key, None)
    env.update(selected)
    command = ["/bin/sh", str(root / "tools/macos/larp.sh"), *run_args]
    print("Candidate settings; benchmark on this Mac before calling them optimized.", flush=True)
    print(json.dumps(selected, indent=2), flush=True)
    print(shlex.join(command), flush=True)
    if not args.dry_run:
        os.execve(command[0], command, env)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        print(f"m5-pro: {error}", file=sys.stderr)
        sys.exit(2)

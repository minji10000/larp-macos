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
    # This title depends on traced light/reflections. RT-off is a visual
    # approximation, reserved for the explicitly selected performance profile.
    "balanced": ("1920x1080", "quality", "1"),
    "rt-performance": ("1664x936", "balanced", "1"),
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


def ray_settings(selected, environment, state):
    """Explicit launch override > saved Mac menu choice > profile default.

    Only use a single title's menu: choosing among several titles' settings
    without knowing which one is being launched would leak their preferences.
    This function reads preferences but never rewrites the user's files.
    """
    selected = dict(selected)
    variable = "D3DM_SUPPORT_DXR"
    markers = environment.get("LARP_SET_BY_LAUNCHER", "").split()
    markers = [key for key in markers if key != variable]
    if variable not in environment:
        menus = list((state / "data").glob("*/menu_style.ini"))
        if len(menus) == 1:
            for line in menus[0].read_text(encoding="utf-8-sig", errors="replace").splitlines():
                key, separator, value = line.partition("=")
                if separator and key.strip() == "mac_ray_tracing" and value.strip() in ("0", "1"):
                    selected[variable] = value.strip()
        # Tell LARP this is a default, so F10 > Mac can change it.
        markers.append(variable)
    if selected[variable] not in ("0", "1"):
        raise ValueError("D3DM_SUPPORT_DXR must be 0 or 1.")
    selected["LARP_SET_BY_LAUNCHER"] = " ".join(dict.fromkeys(markers))
    # Derive this from the final RT choice, including caller/menu overrides.
    selected["LARP_ALLOW_NO_RT"] = environment.get(
        "LARP_ALLOW_NO_RT", "1" if selected[variable] == "0" else "0"
    )
    return selected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("title", nargs="?", type=Path, help="Game executable; otherwise read Americas Launcher's GameExe")
    parser.add_argument("--preset", choices=PRESETS, default="balanced")
    parser.add_argument("--console", choices=("series-x", "series-s"), help="Console profile for standalone runs; default series-x")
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
        if args.console is not None:
            raise ValueError("Select Series X/S in Americas Launcher when using --launcher-args; do not also pass --console to the wrapper.")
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
        run_args = ["run", str(title), "--execute", "--console", args.console or "series-x"]
    wine = find_wine(root, state, home, args.wine or os.environ.get("WINE"))
    lib = wine.parent.parent / "lib"
    for needed in [lib / "external/D3DMetal.framework", lib / "wine/x86_64-windows/nvngx-on-metalfx.dll"]:
        if not needed.exists():
            raise ValueError(f"Required D3DMetal/MetalFX component missing: {needed}")
    env = os.environ.copy()
    # Explicit caller overrides remain available for controlled A/B runs.
    selected = {key: env.get(key, value) for key, value in settings(args.preset).items()}
    selected = ray_settings(selected, env, state)
    if selected["D3DM_SUPPORT_DXR"] != "0":
        loader = lib / "wine/x86_64-unix/wine"
        checked = subprocess.run(["/usr/bin/codesign", "--verify", str(loader)], capture_output=True)
        if checked.returncode:
            raise ValueError("Host ray tracing requires a valid signed Wine loader. Use upstream own-wine.sh on a separate copy first, or explicitly choose D3DM_SUPPORT_DXR=0 for approximate lighting.")
    selected.update(WINE=str(wine), LARP_MACOS_HOME=str(state), WINEPREFIX=str(state / "wineprefix"))
    # Do not inherit another runner's cache/save paths into the isolated run.
    for key in ("LARP_CACHE_DIR", "LARP_DATA_DIR"):
        env.pop(key, None)
    env.update(selected)
    command = ["/bin/sh", str(root / "tools/macos/larp.sh"), *run_args]
    print("Candidate settings; benchmark on this Mac before calling them optimized.", flush=True)
    if selected["D3DM_SUPPORT_DXR"] == "0":
        print("Host RT OFF: indirect lighting is approximated and reflection rays miss; this is not equivalent visual quality.", flush=True)
    else:
        print("Host RT ON: traced lighting/reflections enabled; compare image quality and frame times in the same scene.", flush=True)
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

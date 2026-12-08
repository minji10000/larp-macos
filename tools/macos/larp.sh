#!/bin/sh
# Builds larp for Windows and runs it on macOS under CrossOver Wine with
# Apple's D3DMetal (docs/macos.md). Arguments go to larp.exe:
#   tools/macos/larp.sh config
#   tools/macos/larp.sh run "/path/to/your/title/game_scarlett_master.exe" --execute
# A path that exists on the Mac is handed on as Wine names it (Z:\...).
#
# What a run keeps (the translated shaders, the compiled pipelines, saves and
# settings) goes under LARP_MACOS_HOME (~/Library/Application Support/larp-macos):
# the cache in cache/, saves in data/. LARP_CACHE_DIR and LARP_DATA_DIR, as
# Windows paths, move them.
#
# LARP_DIAGNOSTICS=1 builds with the diagnostics feature (debug logs and the
# debugging switches). LARP_CAFFEINATE=0 lets the Mac sleep during a run.
# LARP_METAL_PROFILE=<file> writes where the GPU's time goes, by Metal pass.
# `larp.sh pads` lists the Mac's game pads; LARP_PADS=hid|mfi chooses how
# Wine takes them (docs/macos.md, "Game pads").
set -e
. "$(dirname "$0")/env.sh"
cd "$ROOT"
# `larp.sh pads`: the game pads the Mac has and how a run would take them.
if [ "${1:-}" = pads ]; then
    larp_pads
    exit 0
fi
# No start on a Mac that frees no GPU memory any more (`larp_stuck_exit`):
# the run would add its own to what is held, and the hangs that led here
# come the sooner for it. LARP_START_ANYWAY=1 starts all the same.
if [ "${1:-}" = run ] && [ "${LARP_START_ANYWAY:-0}" != 1 ] && stuck="$(larp_stuck_exit)"; then
    echo "not started: process $stuck of an earlier run has not finished exiting, and macOS frees no GPU memory of ended processes while it stands (docs/macos.md 7.6). Restart the Mac; LARP_START_ANYWAY=1 starts all the same." >&2
    exit 1
fi
if [ "${LARP_DIAGNOSTICS:-0}" = 1 ]; then
    cargo build --quiet --profile diag -p larp --features diagnostics --target "$TARGET"
    larp="$ROOT/target/$TARGET/diag/larp.exe"
else
    cargo build --quiet --release -p larp --target "$TARGET"
    larp="$ROOT/target/$TARGET/release/larp.exe"
fi

windows() { printf 'Z:%s' "$1" | tr / '\\'; }
larp_native_d3dcompiler
mkdir -p "$LARP_MACOS_HOME/cache" "$LARP_MACOS_HOME/data"
export LARP_CACHE_DIR="${LARP_CACHE_DIR:-$(windows "$LARP_MACOS_HOME/cache")}"
export LARP_DATA_DIR="${LARP_DATA_DIR:-$(windows "$LARP_MACOS_HOME/data")}"
# The replacement shaders this build compiled (`apps/larp/build.rs`).
export LARP_SHADER_REPLACE="${LARP_SHADER_REPLACE:-$(windows "$ROOT/target/shader-replace")}"

# The arguments, with the Mac's paths as Wine names them.
count=$#
for arg do
    case "$arg" in
        /*) [ -e "$arg" ] && arg="$(windows "$arg")" ;;
    esac
    set -- "$@" "$arg"
done
shift "$count"

if [ "${1:-}" = run ]; then
    # The title's output size. Its own is 3840x2160 on Series X, more than
    # an Apple GPU draws at a playable rate through D3DMetal with the
    # title's own upscaler, which renders two thirds of it; 1920x1080 is
    # where to start from (the sizes build 1.0.2.1 takes are 1280x720,
    # 1664x936, 1920x1080, 2560x1440 and its own). LARP_RESOLUTION chooses,
    # LARP_RESOLUTION=title is the title's own; unset, the settings menu's
    # row counts (F10, Picture, "Resolution": `resolution` in the title's
    # settings.ini), and 1920x1080 where that says default. With an
    # upscaler in the title's place (MetalFX, below) the larger sizes are
    # drawn from as few pixels as the row "Upscaler mode" says.
    size=""
    case "${LARP_RESOLUTION:-}" in
        '')
            for settings in "$LARP_MACOS_HOME"/data/*/settings.ini; do
                [ -f "$settings" ] || continue
                size="$(sed -n 's/^ *resolution *= *\([0-9][0-9]*x[0-9][0-9]*\) *$/\1/p' "$settings" | tr -d '\r' | tail -1)"
            done
            if [ -z "$size" ]; then
                export LARP_RESOLUTION=1920x1080
                size=1920x1080
            fi ;;
        title)
            unset LARP_RESOLUTION
            size=3840x2160 ;;
        *) size="$LARP_RESOLUTION" ;;
    esac
    # A title left in the prefix (hung, or its window closed while it ran)
    # keeps its GPU memory; a second one on top can run the Mac out of it.
    "$(dirname "$WINE")/wineserver" -k 2>/dev/null || true
    "$(dirname "$WINE")/wineserver" -w 2>/dev/null || true
    # A Retina display in its own pixels where the output is wide enough to
    # need them (`env.sh`).
    case "$size" in
        4k | 4K | 2160p) larp_retina 3840 ;;
        1440p) larp_retina 2560 ;;
        *x*) larp_retina "${size%%x*}" ;;
        *) larp_retina 0 ;;
    esac
    # Host ray tracing is off unless asked for: by D3DM_SUPPORT_DXR=1, or by
    # the settings menu's row (F10, Mac, "Host ray tracing"), which the menu
    # keeps in its file and this script reads, as D3DMetal takes its switch
    # when the process starts. With it the card faults within minutes: a
    # compute program reads memory that is not mapped, or the card cannot
    # stop the program, macOS restarts the GPU, and after a few restarts it
    # ignores what the title submits (docs/macos.md, 7.1). Without it an
    # ambient light of the layer's stands in for the title's traced light
    # (docs/macos.md, 4.17; LARP_AMBIENT=0 for none: interiors are then
    # nearly black).
    if [ -z "${D3DM_SUPPORT_DXR+set}" ]; then
        D3DM_SUPPORT_DXR=0
        # (the menu's file lies beside the title's settings, by title id)
        for menu in "$LARP_MACOS_HOME"/data/*/menu_style.ini; do
            [ -f "$menu" ] || continue
            case "$(sed -n 's/^ *mac_ray_tracing *= *//p' "$menu" | tr -d '\r' | tail -1)" in
                1) D3DM_SUPPORT_DXR=1 ;;
            esac
        done
        # The layer is told that this was not fixed by whoever started it:
        # the menu's row is then free to change it for the next start.
        export LARP_SET_BY_LAUNCHER="D3DM_SUPPORT_DXR"
    fi
    export D3DM_SUPPORT_DXR
    # Whether this Wine's loader has a code signature: the title's GPU page
    # faults came only without one (docs/macos.md, "A signed loader").
    loader_signed=0
    if [ -x /usr/bin/codesign ] && /usr/bin/codesign -dv "$(dirname "$WINE")/../lib/wine/x86_64-unix/wine" > /dev/null 2>&1; then
        loader_signed=1
    fi
    # With host ray tracing the layer answers three programs' rays as
    # misses where LARP_RT_MISS is not set: the two that brought the page
    # faults and the one that hung the card. Without those rays the screen's
    # shadows show in blocks, and on a signed loader the faults do not come:
    # there every ray is traced. It is the launcher's own choice, named as
    # such, so the menu's rows for the families still go before it.
    if [ "$D3DM_SUPPORT_DXR" = 1 ] && [ -z "${LARP_RT_MISS+set}" ] && [ "$loader_signed" = 1 ]; then
        export LARP_RT_MISS=0
        export LARP_SET_BY_LAUNCHER="${LARP_SET_BY_LAUNCHER:+$LARP_SET_BY_LAUNCHER }LARP_RT_MISS"
    fi
    # Which of the title's rays are answered as misses in the layer's own
    # programs is the layer's to say where LARP_RT_MISS is not set
    # (docs/macos.md 4.19): the reflections' without host ray tracing, the
    # three programs that break the card with it.
    if [ "$D3DM_SUPPORT_DXR" = 0 ]; then
        # The layer stops on a host device that reports no ray tracing
        # (exit code 78) unless it is told to run anyway: here it is, the
        # two stand-ins above take the place of what is dropped.
        export LARP_ALLOW_NO_RT="${LARP_ALLOW_NO_RT:-1}"
    fi
    # DLSS and DLSS frame generation answered by MetalFX, where this Wine
    # has Apple's NGX core (`env.sh`).
    larp_metalfx "$(dirname "$larp")"
    if [ "$loader_signed" = 0 ]; then
        echo "note: this Wine's loader has no code signature: GPU page faults were seen only so; tools/macos/own-wine.sh makes a signed copy" >&2
    fi
    # The game pads, as Wine's HID bus is to take them (`env.sh`).
    larp_pads >&2
    # Metal compiles on every core while the layer makes its pipelines
    # (`metal-compile.m`; LARP_METAL_COMPILE=off leaves Metal as it is).
    if [ -n "$LARP_METAL_SHIM" ] && [ "${LARP_METAL_COMPILE:-max}" != off ]; then
        export DYLD_INSERT_LIBRARIES="$LARP_METAL_SHIM${DYLD_INSERT_LIBRARIES:+:$DYLD_INSERT_LIBRARIES}"
    fi
    # The card's time by Metal pass, written to the file LARP_METAL_PROFILE
    # names (`metal-profile.m`).
    if [ -n "${LARP_METAL_PROFILE:-}" ] && [ -n "$LARP_METAL_PROFILE_SHIM" ]; then
        export DYLD_INSERT_LIBRARIES="$LARP_METAL_PROFILE_SHIM${DYLD_INSERT_LIBRARIES:+:$DYLD_INSERT_LIBRARIES}"
    fi
    # Libraries of one's own for the title's process (a tracer, say):
    # macOS hands DYLD_INSERT_LIBRARIES on through no program of its own,
    # the shell that runs this script among them, so they are named here.
    if [ -n "${LARP_INSERT_LIBRARIES:-}" ]; then
        export DYLD_INSERT_LIBRARIES="$LARP_INSERT_LIBRARIES${DYLD_INSERT_LIBRARIES:+:$DYLD_INSERT_LIBRARIES}"
    fi
    # Two helpers live as long as the title: this process, which becomes
    # Wine and stays the title's (`exec` below). Each watches it by its
    # number and is deaf to a hangup, which the terminal sends to everything
    # started from it when its window is closed: the title lives on then,
    # and a helper that did not was gone for the rest of the run (seen: a
    # title with no caffeinate and no pad watcher beside it, its pad not
    # found).
    # Keep the Mac and its display awake: macOS throttles a program whose
    # window is hidden by display sleep (App Nap), and a first run compiles
    # pipelines for a long while with nobody at the keyboard. (Beside Wine,
    # not around it: started through caffeinate, Wine would lose
    # DYLD_INSERT_LIBRARIES, which macOS hands on through no program of its
    # own.)
    if [ "${LARP_CAFFEINATE:-1}" != 0 ] && [ -x /usr/bin/caffeinate ]; then
        (trap '' HUP; exec /usr/bin/caffeinate -dim -w $$) > /dev/null 2>&1 &
    fi
    # A pad that speaks only the Xbox protocol is in that mode again each
    # time it is plugged in: for as long as this process (Wine, from here)
    # lives, the protocol is begun with every such pad that comes onto the
    # bus, and Wine's SDL then finds it as it finds one plugged in before
    # the start (`pad-wake.c`; LARP_PAD_WAKE=0 leaves pads alone).
    # (Without the libraries above: they are for the title's process, and
    # one of another architecture ends a program of the Mac's before it
    # starts.)
    if [ -n "$LARP_PAD_WAKE_TOOL" ] && [ "${LARP_PAD_WAKE:-1}" != 0 ]; then
        (trap '' HUP; DYLD_INSERT_LIBRARIES= exec "$LARP_PAD_WAKE_TOOL" --watch $$) >&2 &
    fi
fi
exec "$WINE" "$larp" "$@"

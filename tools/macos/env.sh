#!/bin/sh
# Sourced by the macOS scripts (docs/macos.md); not run by itself. After it:
#   ROOT      the top of this checkout
#   TARGET    the Rust target the Windows build is made for
#   WINE      a Wine with Apple's D3DMetal beside it (CrossOver's, patched)
#   DXC       the replacement shaders' compiler (`apps/larp/build.rs`)
# and the environment Wine and Rosetta want. Anything already set wins.

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TARGET=x86_64-pc-windows-gnullvm
# Homebrew's rustup is keg-only, so another cargo (Homebrew's rust) can come
# first on PATH, and that one has no Windows standard library.
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"

# Where everything a run makes goes: outside this checkout, where the layer
# refuses to write (`.larp-root`).
LARP_MACOS_HOME="${LARP_MACOS_HOME:-$HOME/Library/Application Support/larp-macos}"

# A Wine that D3DMetal works with: this checkout's own, or the one a
# VIctory-macOS checkout built (its setup leaves a link in the cache folder).
if [ -z "${WINE:-}" ]; then
    for wine in \
        "$ROOT/target/wine-cx/bin/wine" \
        "$LARP_MACOS_HOME/wine-cx/bin/wine" \
        "$HOME/Library/Caches/victory-macos/target/wine-cx/bin/wine"; do
        [ -x "$wine" ] && { WINE="$wine"; break; }
    done
fi
[ -n "${WINE:-}" ] && [ -x "$WINE" ] || {
    echo "no Wine found: set WINE to the wine binary of a CrossOver Wine build with D3DMetal (docs/macos.md)" >&2
    exit 1
}
WINE_LIB="$(cd "$(dirname "$WINE")/../lib" && pwd)"
[ -d "$WINE_LIB/external/D3DMetal.framework" ] || {
    echo "D3DMetal is missing beside $WINE: copy the redist/lib folder of Apple's Game Porting Toolkit over $WINE_LIB" >&2
    exit 1
}
export WINE

# The replacement shaders are compiled with the DXC that D3DMetal ships.
if [ -z "${DXC:-}" ]; then
    DXC_LIB="${DXC_LIB:-$WINE_LIB/external/D3DMetal.framework/Versions/A/Resources/libdxcompiler.dylib}"
    DXC="$ROOT/target/macos/dxc-d3dmetal"
    if [ ! -x "$DXC" ] || [ "$ROOT/tools/macos/dxc-d3dmetal.cpp" -nt "$DXC" ]; then
        mkdir -p "$ROOT/target/macos"
        /usr/bin/clang++ -arch x86_64 -std=c++17 -O2 -o "$DXC" "$ROOT/tools/macos/dxc-d3dmetal.cpp" || {
            echo "could not build $DXC" >&2
            exit 1
        }
    fi
    export DXC DXC_LIB
fi

# The shim that lets Metal compile on every core (`metal-compile.m`), for
# `larp.sh` to load into the title's process.
LARP_METAL_SHIM="$ROOT/target/macos/liblarp-metal.dylib"
if [ ! -f "$LARP_METAL_SHIM" ] || [ "$ROOT/tools/macos/metal-compile.m" -nt "$LARP_METAL_SHIM" ]; then
    mkdir -p "$ROOT/target/macos"
    /usr/bin/clang -arch x86_64 -dynamiclib -fobjc-arc -O2 -framework Metal -framework Foundation \
        -o "$LARP_METAL_SHIM" "$ROOT/tools/macos/metal-compile.m" || LARP_METAL_SHIM=
fi

# The shim that sums the card's time by Metal pass (`metal-profile.m`), for
# `larp.sh` to load when LARP_METAL_PROFILE names the report's file.
LARP_METAL_PROFILE_SHIM="$ROOT/target/macos/liblarp-metal-profile.dylib"
if [ -n "${LARP_METAL_PROFILE:-}" ] && { [ ! -f "$LARP_METAL_PROFILE_SHIM" ] || [ "$ROOT/tools/macos/metal-profile.m" -nt "$LARP_METAL_PROFILE_SHIM" ]; }; then
    mkdir -p "$ROOT/target/macos"
    /usr/bin/clang -arch x86_64 -dynamiclib -fobjc-arc -O2 -framework Metal -framework Foundation \
        -o "$LARP_METAL_PROFILE_SHIM" "$ROOT/tools/macos/metal-profile.m" || LARP_METAL_PROFILE_SHIM=
fi

# The tool that tells which game pads the Mac has and whether Apple's
# GameController framework shows them (`pads.m`), for `larp.sh`.
LARP_PADS_TOOL="$ROOT/target/macos/larp-pads"
if [ ! -f "$LARP_PADS_TOOL" ] || [ "$ROOT/tools/macos/pads.m" -nt "$LARP_PADS_TOOL" ]; then
    mkdir -p "$ROOT/target/macos"
    /usr/bin/clang -fobjc-arc -O2 -framework IOKit -framework GameController -framework Foundation \
        -o "$LARP_PADS_TOOL" "$ROOT/tools/macos/pads.m" || LARP_PADS_TOOL=
fi

# The tool that begins the Xbox protocol with a USB pad that speaks only it
# (`pad-wake.c`), which moves some pads to a mode the Mac has a driver for.
# It needs libusb (`brew install libusb`); without it such a pad stays unseen.
LARP_PAD_WAKE_TOOL="$ROOT/target/macos/larp-pad-wake"
if [ ! -f "$LARP_PAD_WAKE_TOOL" ] || [ "$ROOT/tools/macos/pad-wake.c" -nt "$LARP_PAD_WAKE_TOOL" ]; then
    usb=""
    for prefix in "${LIBUSB_PREFIX:-}" /opt/homebrew/opt/libusb /usr/local/opt/libusb; do
        [ -n "$prefix" ] && [ -f "$prefix/include/libusb-1.0/libusb.h" ] && { usb="$prefix"; break; }
    done
    if [ -n "$usb" ]; then
        mkdir -p "$ROOT/target/macos"
        /usr/bin/clang -O2 -I"$usb/include/libusb-1.0" -L"$usb/lib" -Wl,-rpath,"$usb/lib" -lusb-1.0 \
            -o "$LARP_PAD_WAKE_TOOL" "$ROOT/tools/macos/pad-wake.c" 2>/dev/null || LARP_PAD_WAKE_TOOL=
    else
        LARP_PAD_WAKE_TOOL=
    fi
fi

# A Wine process that does not finish exiting (docs/macos.md 7.6): its number,
# if there is one. A title's process ended while its GPU queue was hung has
# stayed in `ps`'s state E for good, at no memory of its own, and from then
# on macOS freed nothing the GPU driver held for any process that ended: each
# later run of the title left its eight gigabytes or so behind, until the
# Mac was restarted. A small process passes through that state in
# milliseconds and a title's, with its tens of gigabytes to give back, in
# seconds: one that is still in it after twenty is taken for stuck.
larp_stuck_exit() {
    seen="$(ps -axo pid=,stat=,comm= | awk '$2 ~ /E/ && $3 ~ /^\((wine|wineserver|explorer|winedevice|larp)/ {print $1}')"
    [ -n "$seen" ] || return 1
    tries=0
    while [ "$tries" -lt 10 ]; do
        sleep 2
        tries=$((tries + 1))
        left=""
        for pid in $seen; do
            if ps -o stat= -p "$pid" 2> /dev/null | grep -q E; then
                left="$left $pid"
            fi
        done
        seen="$left"
        [ -n "$seen" ] || return 1
    done
    set -- $seen
    echo "$1"
}

# Game pads for the run that follows (docs/macos.md, "Game pads"). Wine's
# HID bus leaves pads to SDL, and SDL leaves a pad to Apple's GameController
# framework when that says it supports the pad's HID device. For a pad the
# framework then does not show, nobody has it and XInput sees none: SDL is
# told to take pads from IOHID itself (SDL_JOYSTICK_MFI=0) when the Mac has
# HID pads and the framework shows no controller. LARP_PADS=hid or mfi says
# which without looking. The pads' button mappings SDL may lack come from
# `pads.txt` and, if it is there, LARP_MACOS_HOME/gamecontrollerdb.txt.
# Prints what it found and chose.
larp_pads() {
    # A pad in its Xbox mode is asked to begin the protocol first; one that
    # answers by changing its mode is back on the bus a second or two later.
    if [ -n "$LARP_PAD_WAKE_TOOL" ] && [ "${LARP_PAD_WAKE:-1}" != 0 ]; then
        woken="$("$LARP_PAD_WAKE_TOOL" 2>/dev/null || true)"
        if [ -n "$woken" ]; then
            printf '%s\n' "$woken" | sed 's/^woken /pads: began the Xbox protocol with /'
            tries=0
            while [ $tries -lt 8 ] && ! "$LARP_PADS_TOOL" 2>/dev/null | grep -q '^pad '; do
                sleep 0.5
                tries=$((tries + 1))
            done
        fi
    fi
    found=""
    [ -z "$LARP_PADS_TOOL" ] || found="$("$LARP_PADS_TOOL" 2>/dev/null || true)"
    [ -z "$found" ] || printf '%s\n' "$found"
    # With no pad on the Mac there is nothing to look at, and Wine's SDL is
    # told only once how to take pads: the way of the last run that had a
    # pad is taken again (`pads-route` in LARP_MACOS_HOME), so that the same
    # pad plugged in while the title runs is found.
    route="$LARP_MACOS_HOME/pads-route"
    case "${LARP_PADS:-auto}" in
        hid) export SDL_JOYSTICK_MFI=0 ;;
        mfi) ;;
        *)
            if [ -n "${SDL_JOYSTICK_MFI:-}" ]; then
                :
            elif printf '%s\n' "$found" | grep -q '^pad '; then
                if printf '%s\n' "$found" | grep -q '^gamecontroller 0$'; then
                    export SDL_JOYSTICK_MFI=0
                    echo hid > "$route" 2>/dev/null || true
                else
                    echo mfi > "$route" 2>/dev/null || true
                fi
            elif [ "$(cat "$route" 2>/dev/null)" = hid ]; then
                # (`pads.m` says nothing at all when the Mac has no HID pad.)
                export SDL_JOYSTICK_MFI=0
                echo "pads: none on the Mac now; as at the last run with one:"
            fi ;;
    esac
    if [ "${SDL_JOYSTICK_MFI:-}" = 0 ]; then
        echo "pads: taken from IOHID by SDL (SDL_JOYSTICK_MFI=0)"
    else
        echo "pads: left to the GameController framework where it supports them"
    fi
    if [ -z "${SDL_GAMECONTROLLERCONFIG:-}" ]; then
        SDL_GAMECONTROLLERCONFIG="$(grep -v '^#' "$ROOT/tools/macos/pads.txt" | grep , || true)"
        export SDL_GAMECONTROLLERCONFIG
    fi
    if [ -z "${SDL_GAMECONTROLLERCONFIG_FILE:-}" ] && [ -f "$LARP_MACOS_HOME/gamecontrollerdb.txt" ]; then
        export SDL_GAMECONTROLLERCONFIG_FILE="$LARP_MACOS_HOME/gamecontrollerdb.txt"
    fi
}

export WINEPREFIX="${WINEPREFIX:-$LARP_MACOS_HOME/wineprefix}"
export WINEDEBUG="${WINEDEBUG:--all}"
# No Mono or Gecko prompts in a new prefix, no crash dialog, and D3DMetal's
# D3D12 and DXGI (Wine's builtins there) rather than any DLL beside the program.
export WINEDLLOVERRIDES="mscoree,mshtml=;winedbg.exe=d;d3d12,d3d12core,dxgi=b${WINEDLLOVERRIDES:+;$WINEDLLOVERRIDES}"
# Rosetta runs AVX and AVX2 but only says so when asked, and the title checks.
export ROSETTA_ADVERTISE_AVX="${ROSETTA_ADVERTISE_AVX:-1}"
# Mach semaphores for Wine's synchronisation in place of wineserver round
# trips, where this Wine has them (CrossOver's does).
export WINEMSYNC="${WINEMSYNC:-1}"

# A Retina display as Wine's Mac driver shows it. Unless its RetinaMode says
# otherwise the driver counts in points: the built-in display of a 16-inch
# MacBook Pro is then 1728x1117, a picture wider than that is scaled down to
# it by the layer and doubled again by macOS, and nothing above 1728 pixels
# across is ever seen. With RetinaMode the display is its 3456x2234 pixels:
# an output of 2560x1440 is shown pixel for pixel and one of 3840x2160
# scaled down once, and a window of 1920x1080 is half as large on the
# screen as before. So the mode follows the output's width, `$1`: on from
# 2560 pixels, off below; LARP_RETINA=1 or 0 fixes it. Written into the
# prefix named by WINEPREFIX only when it changes, with the prefix at rest.
larp_retina() {
    case "${LARP_RETINA:-auto}" in
        1) want=y ;;
        0) want=n ;;
        *) if [ "${1:-0}" -ge 2560 ] 2> /dev/null; then want=y; else want=n; fi ;;
    esac
    reg="$WINEPREFIX/user.reg"
    [ -f "$reg" ] || return 0
    now="$(awk '/^\[Software\\\\Wine\\\\Mac Driver\]/ { on = 1; next } /^\[/ { on = 0 } on && /^"RetinaMode"=/ { v = $0 } END { print v }' "$reg" \
        | sed 's/.*="\(.\).*/\1/' | tr 'YN' 'yn')"
    [ "${now:-n}" != "$want" ] || return 0
    "$WINE" reg add 'HKCU\Software\Wine\Mac Driver' /v RetinaMode /d "$want" /f > /dev/null 2>&1 || true
    "$(dirname "$WINE")/wineserver" -w 2> /dev/null || true
}

# Apple's NGX core, which answers NVIDIA's DLSS calls with MetalFX (the
# temporal scaler for DLSS, the frame interpolator for DLSS frame
# generation; docs/macos.md). A Wine with D3DMetal copied over its `lib` has
# it as `nvngx-on-metalfx.dll`, and it sets itself up only under the name
# `nvngx.dll`: loaded under its own it leaves again at once, and `nvngx.dll`
# is the name the layer and every title look for NGX under. So both halves
# are offered to Wine under that name from a folder of ours (WINEDLLPATH):
# the Windows half as a copy, the Unix half as a link to D3DMetal's shared
# library, which is what the Wine's own `nvngx-on-metalfx.so` is. Nothing of
# the Wine is changed. Called by `larp.sh` for a run; D3DM_ENABLE_METALFX=0,
# Apple's switch for it, leaves all of it out.
#
# Frame generation is another matter: D3DMetal answers NGX's with MetalFX's
# frame interpolator only for a program that has a file `nvngx_dlssg.dll`
# in its folder (it looks through the folder when it starts: the name alone
# counts, as the sign of a title that ships DLSS frame generation; without
# it, "Unsupported: Frame interpolation not present on this OS"). The layer
# is the one that asks NGX for generated frames here, whatever the title
# ships, so an empty file of that name is put beside larp.exe, `$1` being
# its folder, where there is none.
larp_metalfx() {
    [ "${D3DM_ENABLE_METALFX:-1}" != 0 ] || return 0
    lib="$(cd "$(dirname "$WINE")/../lib" 2> /dev/null && pwd)" || return 0
    core="$lib/wine/x86_64-windows/nvngx-on-metalfx.dll"
    shared="$lib/external/libd3dshared.dylib"
    [ -f "$core" ] && [ -f "$shared" ] || return 0
    # (A Wine that has the core under NVIDIA's name needs no folder of ours.)
    if [ ! -f "$lib/wine/x86_64-windows/nvngx.dll" ]; then
        dlls="$LARP_MACOS_HOME/wine-dlls"
        mkdir -p "$dlls/x86_64-windows" "$dlls/x86_64-unix"
        /usr/bin/cmp -s "$core" "$dlls/x86_64-windows/nvngx.dll" || cp -f "$core" "$dlls/x86_64-windows/nvngx.dll"
        [ "$(readlink "$dlls/x86_64-unix/nvngx.so" 2> /dev/null)" = "$shared" ] || ln -sf "$shared" "$dlls/x86_64-unix/nvngx.so"
        export WINEDLLPATH="$dlls${WINEDLLPATH:+:$WINEDLLPATH}"
    fi
    if [ -n "${1:-}" ] && [ -d "$1" ] && [ ! -e "$1/nvngx_dlssg.dll" ]; then
        : > "$1/nvngx_dlssg.dll"
    fi
    export D3DM_ENABLE_METALFX=1
}

# Microsoft's HLSL compiler in place of Wine's, once `get-d3dcompiler.sh` has
# fetched it: put into the prefix named by WINEPREFIX (made first if it is
# not there yet) and asked for by name. Called by the scripts once their
# prefix is chosen. Without the file Wine's own compiler stays, which
# refuses some of the layer's shaders (docs/macos.md).
larp_native_d3dcompiler() {
    dll="$LARP_MACOS_HOME/bin/d3dcompiler_47.dll"
    [ -f "$dll" ] || {
        echo "note: no $dll (tools/macos/get-d3dcompiler.sh fetches it): Wine's own HLSL compiler is used" >&2
        return 0
    }
    system="$WINEPREFIX/drive_c/windows/system32"
    if [ ! -d "$system" ]; then
        mkdir -p "$(dirname "$WINEPREFIX")"
        "$WINE" wineboot -i > /dev/null 2>&1 || true
        "$(dirname "$WINE")/wineserver" -w 2> /dev/null || true
    fi
    [ -d "$system" ] || return 0
    /usr/bin/cmp -s "$dll" "$system/d3dcompiler_47.dll" || cp -f "$dll" "$system/d3dcompiler_47.dll"
    export WINEDLLOVERRIDES="$WINEDLLOVERRIDES;d3dcompiler_47=n,b"
}

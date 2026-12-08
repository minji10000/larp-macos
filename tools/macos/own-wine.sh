#!/bin/sh
# A Wine of the layer's own, with a code signature on its loader (docs/macos.md).
#
# The scripts run whatever Wine `env.sh` finds, most often one that another
# project built. A Wine built from source has no code signature on its
# loader, the program every Wine process is, and macOS treats a process
# with none differently: its Neural Engine refuses the models D3DMetal asks
# for when a D3D12 device is made ("com.apple.appleneuralengine Code=26 ...
# doCompileModel:csIdentity: ... Bad argument error", three times at every
# start), and on the Mac this was measured on, the title's GPU page faults
# came only in runs of an unsigned loader: none in twelve starts with a
# signed one, in six of twelve without (docs/macos.md has the runs).
#
# This makes a clone of the Wine the scripts find in LARP_MACOS_HOME/wine-cx,
# which is where they look before they take a borrowed one, and signs its
# loader ad hoc (`codesign -s -`: no certificate, no account). On APFS the
# clone shares its blocks with what it was made from (`cp -c`), so it takes
# no space; the Wine it was made from is not changed, and may be removed
# or rebuilt without this one going with it.
#
#   tools/macos/own-wine.sh            make it, or sign it if it is there unsigned
#   tools/macos/own-wine.sh --check    say which Wine the scripts run and whether its loader is signed
#   tools/macos/own-wine.sh --remove   take it away: the scripts run the borrowed Wine again
set -e
# (The check is for any Wine; only the clone is this script's to change.)
. "$(dirname "$0")/env.sh"
own="$LARP_MACOS_HOME/wine-cx"
# The process's program: the launcher in `bin` starts this one.
loader="lib/wine/x86_64-unix/wine"

signed() { /usr/bin/codesign -dv "$1" > /dev/null 2>&1; }

case "${1:-}" in
    --check)
        root="$(cd "$(dirname "$WINE")/.." && pwd)"
        if signed "$root/$loader"; then
            echo "$root: its loader is signed"
        else
            echo "$root: its loader has NO code signature (tools/macos/own-wine.sh makes a signed clone)"
        fi
        exit 0 ;;
    --remove)
        rm -rf "$own"
        echo "removed $own"
        exit 0 ;;
    '') ;;
    *)
        echo "usage: tools/macos/own-wine.sh [--check | --remove]" >&2
        exit 2 ;;
esac

if [ ! -x "$own/bin/wine" ]; then
    from="$(cd "$(dirname "$WINE")/.." && pwd)"
    [ -f "$from/$loader" ] || { echo "no Wine loader at $from/$loader" >&2; exit 1; }
    mkdir -p "$LARP_MACOS_HOME"
    # A clone where the file system makes them, a copy where it does not.
    /bin/cp -Rcp "$from" "$own" 2> /dev/null || { rm -rf "$own"; /bin/cp -Rp "$from" "$own"; }
    echo "cloned $from"
fi
for program in "$loader" bin/wine; do
    [ -f "$own/$program" ] || continue
    signed "$own/$program" || /usr/bin/codesign -f -s - "$own/$program"
done
signed "$own/$loader" || { echo "the loader of $own could not be signed" >&2; exit 1; }
echo "$own: its loader is signed; the scripts run this Wine from now on"

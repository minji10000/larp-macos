#!/bin/sh
# Build the LARP source and adapt its paths to Americas Launcher 2.0.16.
# Reuses this Mac's existing Wine/GPTK installation; never modifies it.
set -eu
ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"
export PATH="/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:$PATH"
export LARP_MACOS_HOME="${LARP_MACOS_HOME:-$HOME/Library/Application Support/larp-m5-pro}"
export WINEPREFIX="$LARP_MACOS_HOME/wineprefix"
if [ -z "${WINE:-}" ]; then
    for candidate in "$ROOT/target/wine-cx/bin/wine" \
        "$LARP_MACOS_HOME/wine-cx/bin/wine" \
        "$HOME/Library/Caches/macbox-gdk/target/wine-cx/bin/wine" \
        "$HOME/Library/Caches/victory-macos/target/wine-cx/bin/wine"; do
        if [ -x "$candidate" ]; then WINE="$candidate"; break; fi
    done
fi
export WINE="${WINE:-}"
[ -x "$WINE" ] || {
    echo 'No CrossOver Wine runtime found. Install MacBox in Americas Launcher first, or supply WINE=/path/to/wine.' >&2
    exit 1
}
for tool in python3 cargo rustup; do
    command -v "$tool" >/dev/null || { echo "Missing $tool; see docs/macos.md." >&2; exit 1; }
done
# Keep data outside all source trees and make relative state paths unambiguous.
LARP_MACOS_HOME="$(python3 - "$LARP_MACOS_HOME" "$ROOT" <<'PY'
from pathlib import Path
import sys
state, root = (Path(p).expanduser().resolve() for p in sys.argv[1:])
if state == root or root in state.parents:
    sys.exit('LARP_MACOS_HOME must be outside the source checkout.')
for parent in (state, *state.parents):
    if (parent / '.larp-root').exists():
        sys.exit('LARP_MACOS_HOME must not be inside another LARP checkout.')
print(state)
PY
)"
export LARP_MACOS_HOME WINEPREFIX="$LARP_MACOS_HOME/wineprefix"
toolchain="$(sed -n 's/^channel = "\([^"]*\)"$/\1/p' rust-toolchain.toml)"
[ -n "$toolchain" ] || { echo 'Missing pinned Rust toolchain.' >&2; exit 1; }
export RUSTUP_TOOLCHAIN="$toolchain"
rustup target add --toolchain "$toolchain" x86_64-pc-windows-gnullvm
# env.sh's ROOT calculation expects a script inside tools/macos, as this is.
. "$ROOT/tools/macos/env.sh"
mkdir -p "$LARP_MACOS_HOME/bin" "$ROOT/target"
# Reuse an installed Microsoft compiler only if it matches upstream's pin.
compiler="$LARP_MACOS_HOME/bin/d3dcompiler_47.dll"
want=4432bbd1a390874f3f0a503d45cc48d346abc3a8c0213c289f4b615bf0ee84f3
checksum() { /usr/bin/shasum -a 256 "$1" | cut -d' ' -f1; }
if [ ! -f "$compiler" ] || [ "$(checksum "$compiler")" != "$want" ]; then
    for candidate in "$HOME"/Library/Application\ Support/CrossOver/Bottles/*/drive_c/windows/system32/d3dcompiler_47.dll; do
        [ -f "$candidate" ] || continue
        if [ "$(checksum "$candidate")" = "$want" ]; then
            cp "$candidate" "$compiler"
            break
        fi
    done
fi
"$ROOT/tools/macos/get-d3dcompiler.sh"
cargo build --locked --release -p larp --target "$TARGET"
# Launcher uses File.Exists on victory.exe to decide whether setup finished.
# A relative symlink tracks every subsequent rebuild without a stale copy.
alias_file="$ROOT/target/$TARGET/release/victory.exe"
if [ -e "$alias_file" ] || [ -L "$alias_file" ]; then
    [ -L "$alias_file" ] && [ "$(readlink "$alias_file")" = larp.exe ] || {
        echo "Refusing to replace an unrelated file: $alias_file" >&2; exit 1;
    }
else
    ln -s larp.exe "$alias_file"
fi
# Launcher controller setup / Stop Game use these paths. Point them at
# exactly the Wine and isolated prefix this adapter will use.
wine_root="$(CDPATH= cd -- "$(dirname -- "$WINE")/.." && pwd -P)"
link_directory() {
    source_dir="$1"; link_path="$2"
    if [ -e "$link_path" ] || [ -L "$link_path" ]; then
        actual="$(python3 -c 'from pathlib import Path; import sys; print(Path(sys.argv[1]).resolve())' "$link_path")"
        wanted="$(python3 -c 'from pathlib import Path; import sys; print(Path(sys.argv[1]).resolve())' "$source_dir")"
        [ "$actual" = "$wanted" ] || { echo "Refusing to replace $link_path; it points at a different runtime." >&2; exit 1; }
    else
        ln -s "$source_dir" "$link_path"
    fi
}
link_directory "$wine_root" "$ROOT/target/wine-cx"
link_directory "$WINEPREFIX" "$ROOT/target/wineprefix-play"
printf '\nLARP built for Americas Launcher. Candidate M5 Pro settings apply at launch.\n'
printf 'Gameplay performance and image quality still require testing on this Mac.\n'

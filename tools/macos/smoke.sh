#!/bin/sh
# A run of the layer on this Mac with no game files (docs/macos.md): builds
# larp and the stand-in title (`tests/fixtures/stand-in`) for Windows, and
# has larp load, patch and run it under Wine. The stand-in does what a
# title's code does that Rosetta 2 and Wine make hard: AVX masked stores into
# watched memory, and the console processor's own instructions.
#   tools/macos/smoke.sh          # the stand-in through the layer
#   tools/macos/smoke.sh --bare   # the stand-in alone: on a Mac it stops in Rosetta
set -e
. "$(dirname "$0")/env.sh"
cd "$ROOT"
export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-test}"
mkdir -p "$(dirname "$WINEPREFIX")"
larp_native_d3dcompiler
cargo build --quiet --release -p larp --target "$TARGET"
cargo build --quiet --release --manifest-path tests/fixtures/stand-in/Cargo.toml \
    --target-dir target/fixtures --target "$TARGET"
larp="$ROOT/target/$TARGET/release/larp.exe"
title="$ROOT/target/fixtures/$TARGET/release/stand-in.exe"
windows() { printf 'Z:%s' "$1" | tr / '\\'; }
export LARP_SHADER_REPLACE="${LARP_SHADER_REPLACE:-$(windows "$ROOT/target/shader-replace")}"
export LARP_UNKNOWN_BUILD=1 LARP_NO_MODS=1
out="$(mktemp /tmp/larp-smoke.XXXXXX)"
trap 'rm -f "$out"' EXIT
if [ "${1:-}" = --bare ]; then
    "$WINE" "$title" > "$out" 2>&1 &
else
    "$WINE" "$larp" run "$title" --execute > "$out" 2>&1 &
fi
pid=$!
# A minute at most: a store Rosetta cannot resume never returns.
n=0
while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 240 ]; do
    sleep 0.25
    n=$((n + 1))
done
if kill -0 "$pid" 2>/dev/null; then
    kill -9 "$pid" 2>/dev/null || true
    "$(dirname "$WINE")/wineserver" -k 2>/dev/null || true
    grep -E 'stand-in title|code replaced for Rosetta|rosetta error|^host ' "$out" || true
    echo "smoke: the stand-in title did not end within a minute" >&2
    exit 1
fi
grep -E 'stand-in title|code replaced for Rosetta|rosetta error|^host |^Error' "$out" || true
grep -q '^stand-in title: ok' "$out" || { echo "smoke: failed; the whole output:" >&2; cat "$out" >&2; exit 1; }
echo "smoke: ok"

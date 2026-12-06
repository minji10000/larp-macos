#!/bin/sh
# Fetches Microsoft's HLSL compiler (d3dcompiler_47.dll, x64) for the macOS
# route (docs/macos.md), the way winetricks' `d3dcompiler_47` does: from
# Mozilla's fxc2 repository, checked against the same SHA-256.
#
# Why: the layer compiles HLSL of its own at run time with `D3DCompile`
# (the indirect-argument clamp, the host ray-tracing passes, the compare and
# fetch passes of card memory, the sharpeners). Under Wine that is
# vkd3d-shader's compiler, and CrossOver 26.3's refuses the clamp ("Store to
# indexed TGSM") and a ray-tracing pass ("Load4 is not defined on
# RWByteAddressBuffer"): indirect draws are then dropped and host ray tracing
# is off. With this file in place `env.sh` puts it into the Wine prefix and
# asks Wine for it in place of its own.
#
# The file is Microsoft's, redistributable with applications; it is kept
# outside the checkout, in LARP_MACOS_HOME/bin.
set -e
home="${LARP_MACOS_HOME:-$HOME/Library/Application Support/larp-macos}"
want=4432bbd1a390874f3f0a503d45cc48d346abc3a8c0213c289f4b615bf0ee84f3
url=https://raw.githubusercontent.com/mozilla/fxc2/master/dll/d3dcompiler_47.dll
out="$home/bin/d3dcompiler_47.dll"
sum() { /usr/bin/shasum -a 256 "$1" | cut -d' ' -f1; }
if [ -f "$out" ] && [ "$(sum "$out")" = "$want" ]; then
    echo "already there: $out"
    exit 0
fi
mkdir -p "$home/bin"
tmp="$out.part"
/usr/bin/curl --fail --location --silent --show-error -o "$tmp" "$url"
got="$(sum "$tmp")"
if [ "$got" != "$want" ]; then
    rm -f "$tmp"
    echo "d3dcompiler_47.dll: SHA-256 is $got, not $want; not kept" >&2
    exit 1
fi
mv -f "$tmp" "$out"
echo "fetched: $out"

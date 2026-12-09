#!/bin/sh
# Run from Terminal when this session cannot reach crates.io.
set -eu
script_dir="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
check_only=0
if [ "${1:-}" = --check ]; then
    check_only=1
    shift
fi
if [ "$#" -gt 1 ]; then
    echo "Usage: $0 [--check] [checkout-directory]" >&2
    exit 2
fi
repo="${1:-${LARP_SOURCE_DIR:-}}"
if [ -z "$repo" ]; then
    for candidate in \
        "$script_dir/../.." \
        "$script_dir/source"; do
        if [ -f "$candidate/Cargo.toml" ] && [ -f "$candidate/crates/larp-core/Cargo.toml" ]; then
            repo="$candidate"
            break
        fi
    done
fi
if [ -z "$repo" ] || [ ! -f "$repo/Cargo.toml" ] || [ ! -f "$repo/crates/larp-core/Cargo.toml" ]; then
    echo "Larp checkout not found. Pass its directory as the script's argument." >&2
    exit 2
fi
cd "$repo"
toolchain="$(sed -n 's/^channel = "\([^"]*\)"$/\1/p' rust-toolchain.toml)"
if [ -z "$toolchain" ]; then
    echo "No pinned Rust channel found in rust-toolchain.toml." >&2
    exit 2
fi
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
printf 'Larp checkout: %s\nPinned Rust: %s\n' "$PWD" "$toolchain"
[ "$check_only" = 0 ] || exit 0
cargo "+$toolchain" fetch --locked --manifest-path "$PWD/Cargo.toml" --target x86_64-pc-windows-gnullvm
printf '\nDependencies fetched. The runner still needs building and benchmarking.\n'

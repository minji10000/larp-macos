#!/bin/sh
# Builds larp for Windows on macOS and runs its tests under Wine with
# D3DMetal (docs/macos.md). Arguments go to `cargo test`:
#   tools/macos/test-wine.sh --workspace --no-fail-fast
#   tools/macos/test-wine.sh -p larp-gpu -- --test-threads=1
set -e
. "$(dirname "$0")/env.sh"
cd "$ROOT"
# Cargo splits the runner on spaces, so the runner is a wrapper script in a
# temporary folder without spaces. A wrapper rather than a symlink: Wine
# finds its loader beside the path it was started from.
RUNNER_DIR="$(mktemp -d /tmp/larp-wine.XXXXXX)"
trap 'rm -f "$RUNNER_DIR/wine"; rmdir "$RUNNER_DIR" 2>/dev/null || true' EXIT
printf '#!/bin/sh\nexec "$WINE" "$@"\n' > "$RUNNER_DIR/wine"
chmod +x "$RUNNER_DIR/wine"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUNNER="$RUNNER_DIR/wine"
# The tests' own prefix, so that they share nothing with a run of the title.
export WINEPREFIX="${LARP_TEST_WINEPREFIX:-$LARP_MACOS_HOME/wineprefix-test}"
mkdir -p "$(dirname "$WINEPREFIX")"
larp_native_d3dcompiler
# D3DMetal reports no ray tracing unless it is asked for (D3DM_SUPPORT_DXR=1),
# and a test that makes the host device fails on such a device unless the
# layer is told to go on without (docs/environment-variables.md).
export LARP_ALLOW_NO_RT="${LARP_ALLOW_NO_RT:-1}"
cargo test --target "$TARGET" "$@"

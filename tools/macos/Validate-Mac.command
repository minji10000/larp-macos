#!/bin/bash
# Runs the checks that need Wine outside a restricted coding session.
set -euo pipefail
here="$(cd -- "$(dirname -- "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
[[ -f "$root/crates/larp-core/Cargo.toml" ]] || {
    echo 'Keep this command inside the extracted source at tools/macos.' >&2
    exit 2
}
cd "$root"
if [[ -z "${LARP_MACOS_HOME:-}" ]]; then
    if [[ -L "$root/target/wineprefix-play" ]]; then
        LARP_MACOS_HOME="$(python3 -c 'from pathlib import Path; import sys; print(Path(sys.argv[1]).resolve().parent)' "$root/target/wineprefix-play")"
    else
        LARP_MACOS_HOME="$HOME/Library/Application Support/larp-m5-pro"
    fi
fi
export LARP_MACOS_HOME
mkdir -p "$LARP_MACOS_HOME/logs"
log="$LARP_MACOS_HOME/logs/validation-$(date +%Y%m%d-%H%M%S).log"
exec > >(tee "$log") 2>&1
echo "Validation log: $log"
./setup.sh
export WINE="$root/target/wine-cx/bin/wine"
python3 tools/macos/test_m5_pro.py
tools/macos/test-wine.sh --workspace --no-fail-fast
tools/macos/smoke.sh
echo 'Build, adapter tests, Wine tests and smoke test completed successfully.'
echo 'Gameplay FPS and visual quality still need a separate comparison.'

#!/bin/sh
# The installed Americas Launcher 2.0.16 invokes this filename for custom
# runners. It remains LARP: only the launcher's entry-point name is adapted.
set -eu
here="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec python3 "$here/m5-pro.py" --preset "${M5_PRO_PRESET:-balanced}" --launcher-args "$@"

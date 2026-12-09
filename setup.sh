#!/bin/sh
# Americas Launcher custom-runner entry point.
set -eu
root="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec /bin/sh "$root/tools/macos/setup-americas.sh" "$@"

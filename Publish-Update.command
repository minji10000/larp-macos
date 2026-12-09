#!/bin/sh
# Publish this checkout to the existing fork; never force-push.
set -eu
cd "$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
expected=https://github.com/minji10000/larp-macos.git
[ "$(git remote get-url --push origin)" = "$expected" ] || {
    echo 'Stopped: origin is not the intended fork.' >&2; exit 1;
}
[ -z "$(git status --porcelain)" ] || {
    echo 'Stopped: review and commit outstanding source changes first.' >&2; exit 1;
}
python3 tools/macos/test_m5_pro.py
git fetch origin refs/heads/macos
git merge-base --is-ancestor FETCH_HEAD HEAD || {
    echo 'Stopped: remote history changed. Merge and validate it first; nothing was overwritten.' >&2; exit 1;
}
git push origin HEAD:refs/heads/macos
echo 'Published source to https://github.com/minji10000/larp-macos/tree/macos'
echo 'Install / Update the custom runner in Americas Launcher to build this revision.'

#!/bin/sh
# Publish this checkout to the existing fork; never force-push.
set -eu
script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# A downloaded copy lives outside the checkout. Allow an explicit path, then
# prefer the script's own checkout, then this Mac's prepared working copy.
if [ -n "${LARP_PUBLISH_REPO:-}" ]; then
    repo_dir=$LARP_PUBLISH_REPO
elif [ -e "$script_dir/.git" ]; then
    repo_dir=$script_dir
else
    repo_dir="$HOME/Documents/Codex/2026-12-09/bro/larp-macos"
fi
if [ ! -e "$repo_dir/.git" ] || [ ! -f "$repo_dir/tools/macos/test_m5_pro.py" ]; then
    echo "Stopped: the prepared checkout was not found at: $repo_dir" >&2
    echo 'Set LARP_PUBLISH_REPO to the full path of your prepared larp-macos checkout.' >&2
    exit 1
fi
cd "$repo_dir"
echo "Publishing checkout: $repo_dir"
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

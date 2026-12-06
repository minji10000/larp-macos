#!/bin/sh
# Runs the title into its world on a Mac and measures it there (docs/macos.md,
# "Measuring"): frame rate from the layer's own frame lines, the GPU's
# utilisation from the system, and what the host refused. For comparing one
# setting against another: the environment is passed on, so
#   tools/macos/bench.sh "/path/to/title/game_scarlett_master.exe"
#   LARP_RESOLUTION=1280x720 tools/macos/bench.sh "/path/to/title/game_scarlett_master.exe"
# measure the same opening scene twice, at two sizes.
#
#   bench.sh <title executable> [seconds in the world, default 60] [arguments for `larp run` ...]
#
# Nobody needs to be at the keyboard: the start screen is answered through
# LARP_INPUT_LIVE (a press of A every four seconds once the listed pipelines
# are made, until the world draws), and LARP_CAPTURE keeps a picture of the
# last frame. The run's log and pictures go under LARP_MACOS_HOME (`logs/`,
# `captures/`), outside the checkout. The run is ended when the time is up.
#
# LARP_FRAME_RATE defaults to 60 here, so that a setting faster than the
# title's cap of 30 shows. The first lines of the world are left out (eight
# seconds), and lines of more than 200 ms a frame are counted apart: a
# pipeline made late, not the scene.
set -e
[ $# -ge 1 ] || { sed -n '2,22p' "$0"; exit 2; }
title="$1"; shift
seconds=60
case "${1:-}" in
    ''|*[!0-9]*) ;;
    *) seconds="$1"; shift ;;
esac
. "$(dirname "$0")/env.sh"

logs="$LARP_MACOS_HOME/logs"; captures="$LARP_MACOS_HOME/captures"
mkdir -p "$logs" "$captures"
log="$logs/bench-$(date +%Y%m%d-%H%M%S).log"
live="$LARP_MACOS_HOME/bench-live.txt"
: > "$live"
windows() { printf 'Z:%s' "$1" | tr / '\\'; }
export LARP_INPUT_LIVE="$(windows "$live")" LARP_CAPTURE="$(windows "$captures")"
export LARP_FRAME_RATE="${LARP_FRAME_RATE:-60}" LARP_SKIP_INTRO="${LARP_SKIP_INTRO:-1}"

"$ROOT/tools/macos/larp.sh" run "$title" --execute "$@" > "$log" 2>&1 &

# The layer's frame lines, without the terminal colours.
lines() { sed 's/\x1b\[[0-9;]*m//g' "$log" 2>/dev/null | grep 'fps,' || true; }
last() { lines | tail -1 | sed -E "s/.*$1.*/\\1/"; }
pause() { half=0; while [ "$half" -lt "$1" ]; do sleep 0.5; half=$((half + 1)); done; }
alive() { pgrep -f '[l]arp\.exe' > /dev/null; }

echo "log: $log"
waited=0
until [ "$(lines | wc -l)" -ge 4 ] && [ "$(last '\(([0-9]+) being made\)')" = 0 ]; do
    pause 2; waited=$((waited + 1))
    [ "$waited" -lt 1800 ] || { echo "the listed pipelines were not made in half an hour"; break; }
    [ "$waited" -lt 30 ] || alive || { echo "the run ended before its pipelines were made: see the log"; exit 1; }
done
echo "pipelines made after $waited s"
presses=0
until [ "$(last ' ([0-9]+) draws\/frame')" -gt 500 ] 2>/dev/null; do
    echo "press A" >> "$live"
    pause 8; presses=$((presses + 1))
    [ "$presses" -lt 90 ] || { echo "the world did not start in six minutes"; break; }
    alive || { echo "the run ended before the world: see the log"; exit 1; }
done
echo "in the world after $((presses * 4)) s more"

gpu="$logs/bench-gpu.txt"; : > "$gpu"
n=0
while [ "$n" -lt $((seconds / 5)) ]; do
    ioreg -r -d 1 -w 0 -c IOAccelerator | grep -o '"Device Utilization %"=[0-9]*' | head -1 >> "$gpu"
    pause 10; n=$((n + 1))
done
touch "$captures/now"; pause 4
"$(dirname "$WINE")/wineserver" -k 2> /dev/null || true

sed 's/\x1b\[[0-9;]*m//g' "$log" | grep 'fps,' | sed -E 's/.*T([0-9]+):([0-9]+):([0-9]+)\.[0-9]+Z.*host: ([0-9.]+) fps, ([0-9.]+) ms\/frame \(([0-9.]+) ms preparing.*; ([0-9.]+) ms on the GPU.* ([0-9]+) draws\/frame.*/\1 \2 \3 \4 \5 \6 \7 \8/' |
    awk '
        { t = $1 * 3600 + $2 * 60 + $3 }
        !world && $8 > 500 { world = 1; t0 = t }
        world && t - t0 >= 8 {
            if ($5 >= 200) { hitches++; next }
            n++; fps[n] = $4; sum += $4; prep += $6; wait += $7; draws += $8
        }
        END {
            if (!n) { print "no lines of the world to measure"; exit }
            # The median: an insertion sort of a few dozen values.
            for (i = 2; i <= n; i++) { v = fps[i]; for (j = i - 1; j >= 1 && fps[j] > v; j--) fps[j + 1] = fps[j]; fps[j + 1] = v }
            median = n % 2 ? fps[(n + 1) / 2] : (fps[n / 2] + fps[n / 2 + 1]) / 2
            printf "world: %d lines of about five seconds (%d more with a hitch over 200 ms): %.1f fps median, %.1f mean, %.1f to %.1f; %.1f ms a frame preparing submissions, %.1f ms waiting for the GPU; %.0f draws a frame\n", n, hitches, median, sum / n, fps[1], fps[n], prep / n, wait / n, draws / n
        }'
awk -F= '{ n++; sum += $2; if ($2 > most) most = $2 } END { if (n) printf "GPU utilisation: %.0f%% mean, %d%% at most (%d samples)\n", sum / n, most, n }' "$gpu"
rm -f "$gpu"
count() { grep -c "$1" "$log" || true; }
echo "host pipelines refused: $(count 'Total mesh size') over Metal's mesh output size, $(count 'Failed to compile fragment function') with a pixel shader Metal's converter does not take, $(count 'interrupted connection') lost to a compiler crash; stalls $(count 'stall: no frame begun')"
# The GPU errors that end runs (docs/macos.md, 7.1).
kinds=""
for kind in PageFault Hang SubmissionsIgnored; do
    grep -q "kIOGPUCommandBufferCallbackError$kind" "$log" && kinds="$kinds $kind"
done
echo "commits Metal ended with an error: $(count 'ExecuteCL MTL4 completion error')${kinds:+ (among them:$kinds)}"
echo "last picture: $(ls -t "$captures"/frame-*.png 2> /dev/null | head -1)"

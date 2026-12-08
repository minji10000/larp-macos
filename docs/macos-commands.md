# macOS: the commands

The commands used to run, watch, test and look into larp on a Mac, each with what it does. The reasons behind them are in [macos.md](macos.md); every `LARP_` variable is in [environment-variables.md](environment-variables.md).

All of them are run from the top of the checkout. A variable written in front of a command holds for that one run only.

```sh
cd /path/to/larp
TITLE="$HOME/Library/Application Support/larp-macos/title/game_scarlett_master.exe"   # your title's executable
```

`TITLE` is only a short name used below. What a run makes (the Wine prefix, caches, saves, logs, pictures) goes under `~/Library/Application Support/larp-macos`, never into the checkout.

## 1. Play

| Command | What it does |
|---|---|
| `tools/macos/larp.sh run "$TITLE" --execute --console series-x` | The normal start. Builds larp from the working tree first, ends a title left over from an earlier run, then runs the title as a Series X at 1920x1080 **without host ray tracing**: an ambient light of the layer's stands in for the traced indirect light, and the reflections' rays are answered as misses. About a minute to the world with warm caches. |
| `LARP_SKIP_INTRO=1 LARP_SKIP_BINK=1 tools/macos/larp.sh run "$TITLE" --execute --console series-x` | The same without the intro movie and the logos. |
| `LARP_RESOLUTION=1280x720 tools/macos/larp.sh run ...` | Another output size for this start. The title takes `1280x720`, `1664x936`, `1920x1080`, `2560x1440`, and `title` for its own 3840x2160. Without the variable the size is the one chosen in the settings menu (`F10`, Picture, "Resolution"), and 1920x1080 where none is. From 2560 pixels across the window is in the display's own pixels on a Retina display (`LARP_RETINA=0` or `1` says otherwise). |
| `LARP_UPSCALER=dlss LARP_UPSCALER_SCALE='ultra performance' LARP_FRAME_GENERATION=4x LARP_FRAME_GENERATOR=mvfg tools/macos/larp.sh run ...` | For this start: MetalFX upscales in the title's own upscaler's place (through Apple's DLSS bridge) from a third of the output size a side, and the layer generates three pictures between two of the title's. The same four are rows of the settings menu, kept in the title's `settings.ini`: "Upscaler", "Upscaler mode", "Frame generation", "Frame generator" ([macos.md, 4.22](macos.md#422-metalfx-in-dlsss-place-generated-frames-and-the-displays-own-pixels)). |
| `LARP_FRAME_RATE=60 tools/macos/larp.sh run ...` | Lifts the title's cap of 30 frames a second (`30`, `40`, `60`). |
| `MTL_HUD_ENABLED=1 tools/macos/larp.sh run ...` | Metal's own frame-time overlay in the window. |
| `tools/macos/own-wine.sh` | Makes a copy of the Wine the scripts find, with a code signature on its loader, and has the scripts run it from then on: on a Wine without one the title's GPU page faults come within minutes ([macos.md, 4.23](macos.md#423-a-signed-loader-and-what-its-absence-costs)). Takes no space on APFS. `--check` says whether the Wine in use is signed, `--remove` goes back. |
| `tools/macos/larp.sh pads` | Lists the game pads the Mac has and says how a run would take them. Nothing is started. |
| `LARP_PADS=hid tools/macos/larp.sh run ...` | Has SDL take the pads from IOHID itself (`mfi`: leaves them to Apple's GameController framework). Unset, the script looks and chooses. |

The first start after a pull that changed the shader translator translates and compiles everything again: about six minutes on a dark first screen. It is not a hang.

## 2. Host ray tracing (experimental)

With host ray tracing the title's own lighting, shadows and reflections are drawn. On a Wine whose loader has no code signature the GPU then faults after some minutes ([macos.md, 7.1](macos.md#71-host-ray-tracing-faults-the-gpu)); on a signed one (`tools/macos/own-wine.sh`, [4.23](macos.md#423-a-signed-loader-and-what-its-absence-costs)) no fault has been seen, and that is how to play with it.

Without a command line: `F10` in the game, tab **Mac**, the second one. The tab is in the menu's new look, which on a Mac is what the menu opens in; if you see the classic panel instead (tabs Picture, Controls, Untested), `M` switches, or the row "Menu style" at the end of its Picture page. "Host ray tracing" there is kept for the next start; with it on, the same tab has a row for each family of rays (reflections, light probes, sun shadows, ...) that switches the family between traced and miss at once, with no restart ([macos.md, 4.20](macos.md#420-rays-switched-while-the-title-runs-and-the-menus-mac-tab)). A variable given on the command line goes first, and its row then shows as fixed.

| Command | What it does |
|---|---|
| `D3DM_SUPPORT_DXR=1 tools/macos/larp.sh run "$TITLE" --execute --console series-x` | **The best so far.** Ray tracing on. With a signed loader every ray is traced, and no fault has been seen. With an unsigned one the three programs that break the card most are answered as misses (the two screen shadow traces and the laser lights' shadow trace: `LARP_RT_MISS=faulting`), which leaves blocks in large shadows, and the title's own light lasts three to five minutes, then page faults or a hang. |
| `D3DM_SUPPORT_DXR=1 LARP_RT_MISS=0 tools/macos/larp.sh run ...` | Ray tracing on for every trace program, whatever the loader (on a signed one the row above gives the same). The picture is right; with an unsigned loader the card faults within minutes, in some runs within the first one. |
| `D3DM_SUPPORT_DXR=1 LARP_RT_MISS=faulting tools/macos/larp.sh run ...` | The three programs answered as misses on a signed loader too: a fifth to a half of a frame a second more where it was measured, and the blocks in large shadows. |
| `D3DM_SUPPORT_DXR=1 LARP_RT_MISS=all tools/macos/larp.sh run ...` | Ray tracing on, the structures are built, and every one of the 64 trace programs is answered as a miss. For telling a fault of the structures from a fault of the queries. |
| `LARP_AMBIENT=0 tools/macos/larp.sh run ...` | The normal start without the ambient stand-in: what the sun does not reach is nearly black. For seeing what the stand-in adds. |
| `LARP_RT_MISS=0 tools/macos/larp.sh run ...` | The normal start with the reflection traces dropped instead of answered as misses (water seen from above is then black). |

`LARP_RT_MISS` takes `0` (none), `1` (the six reflection traces), `faulting` (the three above), `all`, or a list of program hashes separated by commas. A program's hash is the name of its file in `shaders/replace/`; the first line of the file says which of the title's programs it is.

After a run with ray tracing that ended in errors, start the next one fresh (section 3): once macOS ignores the title's submissions the picture stands still for good.

## 3. Stop, and make sure one copy runs

```sh
# Ends a start that is still building and has not reached Wine yet.
# `wineserver -k` alone does not stop that one, and it would come up beside the next start.
pkill -f 'tools/macos/larp.sh run'

# Ends everything in the title's Wine prefix: the title, hung or not.
# (`larp.sh run` does this by itself before it starts a title.)
sh -c '. tools/macos/env.sh; "$(dirname "$WINE")/wineserver" -k' tools/macos/larp.sh

# Shows what is still there. Nothing printed: nothing runs.
# Two titles in one prefix can run the Mac out of GPU memory.
pgrep -fl 'larp\.exe|larp\.sh run|wineserver'

# A process that stays in state E never finished exiting: macOS then frees no GPU memory of
# anything that ends, each run leaves gigabytes behind, and only a restart of the Mac helps
# (macos.md 7.6). `larp.sh run` looks for one and does not start then.
ps -axo pid,stat,etime,comm | awk '$2 ~ /E/'
```

## 4. Watch a run

Send a run's output to a file to read it while it runs:

```sh
LOG="$HOME/Library/Application Support/larp-macos/logs/run.log"
tools/macos/larp.sh run "$TITLE" --execute --console series-x > "$LOG" 2>&1 &
```

```sh
# The layer's last frame line: frames a second, draws a frame, and how many pipelines
# are still `being made` (the title takes its first button once that is 0).
grep -a 'fps,' "$LOG" | tail -1

# How often the card ended a submission because it read memory that is not mapped.
# Each one is printed twice, so halve the count.
grep -ac 'kIOGPUCommandBufferCallbackErrorPageFault' "$LOG"

# The same for submissions the card could not finish in time (also printed twice).
grep -ac 'kIOGPUCommandBufferCallbackErrorHang' "$LOG"

# More than 0: macOS has given up on the title's queue after several restarts of the GPU.
# The run is over; stop it (section 3).
grep -ac 'SubmissionsIgnored' "$LOG"

# The layer's own line when no frame was begun for 20 s.
grep -a 'stall: no frame begun' "$LOG"

# The kernel's side of it: every restart of the GPU in the last ten minutes.
# (`/usr/bin/log` in full: in zsh a plain `log` is a builtin that prints nothing.)
/usr/bin/log show --last 10m --predicate 'senderImagePath CONTAINS "IOGPUFamily"' | grep GPURestart
```

A run's picture and its pad can be had from files, with nobody at the Mac. Both folders are named as Wine names them (`Z:` and backslashes):

```sh
# Saves the next presented frame as frame-<n>.png each time the file `now` is made in the folder.
LARP_CAPTURE='Z:\path\to\folder' tools/macos/larp.sh run "$TITLE" --execute --console series-x
touch /path/to/folder/now
# With LARP_CAPTURE_FULL=1 beside it the files hold every pixel; without, every other one of every other row.

# With ray tracing on: switches a family of rays at once, as the menu's Mac tab does
# (reflections, probes, gathers, sun_shadows, local_shadows, distant_shadows, cache_shadows,
# screen_shadows, laser_shadows, others; traced, miss or auto). The file is read twice a second.
LARP_PIPELINES_FILE='Z:\path\to\pipelines.txt' D3DM_SUPPORT_DXR=1 tools/macos/larp.sh run "$TITLE" --execute --console series-x
echo "rays sun_shadows miss" > /path/to/pipelines.txt

# New host queues and a new swap chain at the next present, as when macOS stops listening to
# a queue (macos.md 4.21): the tag is any word, another one each time.
echo "queues 1" >> /path/to/pipelines.txt

# Plays pad steps from lines added to a file: `press A`, `press A 3000` (held three
# seconds), `down A`, `up A`, `stick l 0 1`, `trigger r 1`.
LARP_INPUT_LIVE='Z:\path\to\live.txt' tools/macos/larp.sh run "$TITLE" --execute --console series-x
echo "press A" >> /path/to/live.txt
```

## 5. Tests and measurements

| Command | What it does |
|---|---|
| `tools/macos/test-wine.sh --workspace --no-fail-fast` | Builds larp for Windows and runs all of its tests under Wine with D3DMetal, in a prefix of their own. Run it after every pull and after a change of code. |
| `tools/macos/test-wine.sh -p larp-gpu <part of a test's name>` | One crate's tests, or only those whose name holds the text. Arguments go to `cargo test`. |
| `tools/macos/smoke.sh` | Runs the small stand-in title through the layer. Needs no game files; says whether the layer loads, patches and runs a program at all on this Mac. |
| `tools/macos/smoke.sh --bare` | The stand-in without the layer. On a Mac it is expected to stop in Rosetta: that is what the layer's patches are for. |
| `tools/macos/bench.sh "$TITLE" 60` | Runs the title into its world with nobody at the keyboard, measures 60 s there (frame rate, GPU utilisation, what the host refused), then ends it. A variable in front compares one setting against another. |
| `tools/macos/larp.sh config` | Any other command of larp's (`config`, `inspect`, `translate`, ...), run under Wine. |
| `tools/macos/get-d3dcompiler.sh` | Fetches Microsoft's HLSL compiler once, checked by its SHA-256. Without it Wine's own compiler refuses two of the layer's shaders. |

## 6. Look into a fault

| Command | What it does |
|---|---|
| `LARP_DIAGNOSTICS=1 tools/macos/larp.sh run ...` | Builds and runs larp with its diagnostics feature: debug logs and the debugging switches. Slower. |
| `LARP_METAL_PROFILE=/path/to/report.txt tools/macos/larp.sh run ...` | Writes where the card's time goes, by kind of Metal pass. |
| `LARP_GPU_TIMING=1 tools/macos/larp.sh run ...` | Every submission is sent, waited for and copied back before the next is prepared. Slower; rules work in flight out as a cause. |

To learn which of the title's programs a failed submission stopped in, build the trail tool and load it into the title's process:

```sh
mkdir -p target/macos
/usr/bin/clang -arch x86_64 -dynamiclib -fobjc-arc -O2 -framework Metal -framework Foundation \
    -o target/macos/liblarp-metal-trail.dylib tools/macos/metal-trail.m
D3DM_SUPPORT_DXR=1 LARP_NAME_THREADS=1 LARP_METAL_TRAIL=each \
    LARP_INSERT_LIBRARIES="$PWD/target/macos/liblarp-metal-trail.dylib" \
    tools/macos/larp.sh run "$TITLE" --execute --console series-x > "$LOG" 2>&1 &
grep -a 'FIRST NOT DONE' "$LOG"
```

`LARP_METAL_TRAIL=each` puts a barrier and a timestamp behind every dispatch; of a submission the card ends, the tool prints the first piece of work that was not done (`FIRST NOT DONE`). `LARP_NAME_THREADS=1` has the layer give that piece the title's program hash as its name. It costs two thirds of the frame rate. `tools/macos/metal-serial.m` is built and loaded the same way (`LARP_METAL_SERIAL=each`: only the barriers).

To see what the window's layer does at each present (how long a drawable is waited for; whether a covered window is what slows a run), build the watcher and load it the same way:

```sh
/usr/bin/clang -arch x86_64 -dynamiclib -fobjc-arc -O2 -framework QuartzCore -framework Metal -framework Foundation \
    -o target/macos/liblarp-metal-drawables.dylib tools/macos/metal-drawables.m
LARP_METAL_DRAWABLES=observe LARP_INSERT_LIBRARIES="$PWD/target/macos/liblarp-metal-drawables.dylib" \
    tools/macos/larp.sh run "$TITLE" --execute --console series-x 2>&1 | grep metal-drawables
```

To look at the frame generator's own pictures, which no captured frame holds: with `LARP_CAPTURE=<folder>` set, `touch <folder>/ours` saves the next twelve pictures it shows as `ours-<n>-title.png` and `ours-<n>-generated-<i>.png`, at half size.

The small D3D12 program that asks D3DMetal one question at a time (null views, reads past a buffer's end, ray queries at bad data, what its NGX core offers):

```sh
(cd tools/macos/probes/order && PATH="/opt/homebrew/opt/rustup/bin:$PATH" cargo build --target x86_64-pc-windows-gnullvm)
sh -c '. tools/macos/env.sh; "$WINE" "$ROOT/tools/macos/probes/order/target/$TARGET/debug/order.exe" "$@"' \
    tools/macos/larp.sh nulls 1 0 read
```

The example asks for a read through a null view and prints `the program ran to its end (read 0x0)`. The modes and their arguments are listed at the top of `tools/macos/probes/order/src/main.rs`. One case a process: a fault ends more than the case. (Homebrew's rustup is not on the path by itself, hence the `PATH`; the scripts in `tools/macos` set it themselves.)

## 7. Take upstream's new commits

The macOS work lives on the local branch `macos`; `main` stays a copy of upstream.

```sh
git status --short                                              # nothing uncommitted first
git fetch origin
git checkout main && git merge --ff-only origin/main            # main becomes upstream's
git branch "backup/macos-before-$(git rev-parse --short main)" macos   # the old tip, kept
git checkout macos && git rebase main                           # our commits onto it
tools/macos/test-wine.sh --workspace --no-fail-fast             # before anything else
tools/macos/larp.sh run "$TITLE" --execute --console series-x   # the first start (section 1)
```

A conflict in the rebase on a commit that upstream has since merged itself is settled by skipping ours (`git rebase --skip`).

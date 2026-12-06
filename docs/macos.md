# macOS (Apple silicon): status and how to run

larp is a Windows program. On a Mac it runs as one: the Windows build under **CrossOver's Wine**, its x86-64 code (the title's with it) translated by **Rosetta 2**, and D3D12 provided by Apple's **D3DMetal** on Metal. Nothing of the layer is native macOS code.

> **Status: the title runs and is not stable yet.** Build 1.0.2.1 boots, shows its menus, plays its opening scene and reaches its first playable scene with a correct picture, at about 24 fps in the opening scene and about 20 fps in the playable one at 1920x1080 on the Mac below, with the GPU as the limit. Runs end early: one of the title's command buffers faults or hangs the GPU, and after the second such error macOS ignores everything the process submits (a black picture, or a stall). [Section 6](#6-the-title-on-this-mac) has the measurements, [section 7](#7-open-problems) what is wrong and what is known about each.

Measured on: MacBook Pro M4 Max (12 performance + 4 efficiency cores, 40 GPU cores, 128 GB), macOS 27.2.1, CrossOver Wine 26.3 (Wine 11.0), D3DMetal 4.0 beta 3.

---

## 1. What you need

| | |
|---|---|
| Homebrew packages | `rustup`, `llvm`, `lld`, `mingw-w64` (the cross toolchain; Xcode's command line tools for the DXC helper) |
| Rust | the toolchain `rust-toolchain.toml` pins, with `rustup target add x86_64-pc-windows-gnullvm` |
| A Wine that D3DMetal works with | CodeWeavers' CrossOver Wine built from source, with Apple's D3DMetal (Game Porting Toolkit, `redist/lib`) copied over its `lib`. Stock Wine does not work with D3DMetal. The scripts look for `target/wine-cx/bin/wine` here, then `~/Library/Application Support/larp-macos/wine-cx`, then the one a [VIctory-macOS](https://github.com/pragyaangaur/VIctory-macOS) checkout's `setup.sh` built (`~/Library/Caches/victory-macos/target/wine-cx`); `WINE=<path>` names another. That project's build also carries two Wine patches worth having (a faster memory-view lookup in `wineserver`, and thread creation that skips Metal's mappings). |
| D3DMetal | **4.0 beta 3 or newer** (VIctory-macOS found depth copies broken in 3.0) |
| Microsoft's HLSL compiler | `tools/macos/get-d3dcompiler.sh` fetches `d3dcompiler_47.dll` (checked by its SHA-256) into `LARP_MACOS_HOME/bin`; the scripts put it into the prefix. Wine's own compiler refuses two of the layer's shaders (4.6) |
| Your own copy of the title | as on Windows; nothing here needs it until you run it |

The Windows target is `x86_64-pc-windows-gnullvm`: it keeps Rust's thread-locals in static TLS as the MSVC target does, which the loader relies on (`windows-gnu` does not). Homebrew has no llvm-mingw, so `tools/macos/gnullvm-cc.sh` and `gnullvm-cxx.sh` drive Homebrew's clang and lld against the mingw-w64 runtime (`.cargo/config.toml` names them). The replacement shaders are compiled with the DXC that D3DMetal ships, through a small command line of our own (`tools/macos/dxc-d3dmetal.cpp`, built on first use).

## 2. Commands

```sh
tools/macos/test-wine.sh --workspace --no-fail-fast   # larp's tests under Wine + D3DMetal
tools/macos/smoke.sh                                  # the stand-in title through the layer (no game files)
tools/macos/smoke.sh --bare                           # the stand-in alone: on a Mac it stops in Rosetta (see 4.2)
tools/macos/larp.sh config                            # any larp command
tools/macos/larp.sh run "/path/to/title/game_scarlett_master.exe" --execute
tools/macos/larp.sh pads                              # the Mac's game pads, and how a run would take them (4.10)
tools/macos/bench.sh "/path/to/title/game_scarlett_master.exe"   # into the world, measured there (section 6)
```

`larp.sh` keeps what a run makes outside the checkout, under `~/Library/Application Support/larp-macos` (`LARP_MACOS_HOME`): the Wine prefix, `cache/` (translated shaders, compiled pipelines) and `data/` (saves, settings). It starts a title at `LARP_RESOLUTION=1920x1080` unless you set one (`title` for the title's own 3840x2160), keeps the Mac awake for the run, and ends a title left over in the prefix first.

Results on the Mac above:

- **Tests:** 458 passed, 0 failed, 22 ignored; the five ignored hardware tests that apply (`every_rebound_stride_table_lives_until_the_list_is_released`, `page_boundary_shader_cache_replays_dispatch`, `readback_write_ranges_on_hardware`, `wait32_mask_on_guest_queues`, `shader_page_boundaries_dispatch` with `--features host`) pass too.
- **Smoke:** the stand-in title is loaded, patched, bound and run to its end.

## 3. What the host offers

D3DMetal 4.0 beta 3 on the M4 Max, as a D3D12 device: feature level 12_2, shader model 6.8, **enhanced barriers**, `ID3D12Device14` and `ID3D12GraphicsCommandList10`, mesh shaders, ray tracing tier 1.1, tiled resources tier 2, resource binding tier 3, GPU upload heaps, wave size 32, 64-bit atomics reported, a view heap of 2,359,296 descriptors made, a memory budget of 110 GB. That is everything the layer's host device asks for. It is not `ID3D12Device15` and has no `D3D12_OPTIONS22`, so buffer views are made by element, as under vkd3d-proton.

The adapter calls itself "AMD Compatibility Mode" with AMD's vendor id. The layer does not take it for an AMD card on a Mac (the `amdxc64` workaround is for AMD's driver), and the start-up advisor (NVIDIA shader heap, memory profile) is skipped there.

D3DMetal's own switches, for experiments: `D3DM_SUPPORT_DXR=0` (no ray tracing: the title's picture is then nearly black, its lighting comes from it), `D3DM_BOUNDS_CHECK`, `D3DM_VENDOR_ID`, `D3DM_ENABLE_METALFX`, `D3DM_MTL4` (`0`: Metal 3 in place of Metal 4; the one title run with it stood still in the world), `D3DM_MAX_FPS`, and `MTL_HUD_ENABLED=1` for Metal's frame-time overlay.

D3DMetal 4 drives the GPU through Metal 4 (`MTL4CommandQueue`). It answers D3D12 timestamp queries with zeros, so the layer's own sums of the card's time (`LARP_CARD_TIMES`) say nothing here; section 6.3 has what does.

## 4. What had to change, and why

### 4.1 Every translated shader needs its own shader hash

D3DMetal keeps compiled shaders in a cache on disk (`$(getconf DARWIN_USER_CACHE_DIR)d3dm/<exe name>/shaders.cache`) and finds them by the DXIL container's `HASH` part together with the shader's length. The translator wrote the same all-zero hash into every container, so two different programs of the same length ran whichever was compiled first, in that run or an earlier one. Three GPU tests showed it (a 16-bit normalized load returned the 8-bit program's result). The `HASH` part now holds the MD5 of the program, as DXC writes it (`crates/larp-shader/src/emit/shader.rs`); D3D12 on Windows does not read it. This changes every translated container, so caches are rebuilt once on every host.

### 4.2 Stores Rosetta cannot resume after a write fault

The layer tracks the title's writes with write faults (write-watched memory, which Wine emulates with page protection, and read-only guards). After such a fault Rosetta cannot resume an **AVX masked store that crosses into the protected page**, nor a **`vcvtps2ph` to memory**: it prints `rosetta error: unexpectedly need to EmulateForward on a synchronous exception` and the thread never returns.

| Store (protection by write watch or by a guard: the same) | wholly in the protected page | starting before it |
|---|---|---|
| `mov` 64-bit, `movups`, `vmovups`/`vmovdqu`/`vmovntdq` 256-bit, `vextractf128`, `rep movsb` | resumes | resumes |
| `vpmaskmovd` (128 and 256 bits), `vmaskmovps` (256 bits) | resumes | **Rosetta stops** |
| `vcvtps2ph` to memory | **Rosetta stops** | **Rosetta stops** |

So where Rosetta runs the process, the loader replaces each such store of every title image, when it maps the image, by a jump to plain stores that do the same (`crates/larp-loader/src/rosetta.rs`, ported from VIctory-macOS's `masked.rs`). Unlike there, a match of the byte scan is patched only when the decoder confirms an instruction begins exactly there (from the image's unwind table, else by decoding from many places before it): a jump written into the middle of another instruction would break it. Unconfirmed matches are left alone and logged with their addresses; Rosetta's message names the address it stopped at.

Plain 256-bit stores resumed on macOS 27.2.1; VIctory-macOS reports them failing on other versions. `smoke.sh --bare` and the table above are quick to redo on another Mac.

### 4.3 The zeroing loop costs an exception each time

The title zeroes memory with `clzero` loops all through a frame. Rosetta's processor has no `clzero`, so each run of the loop is an illegal-instruction exception the layer answers in software. Under Rosetta and Wine that round trip took **about 20 µs**; with the loop replaced at load by the same loop with plain stores of zero it takes **0.9 µs for 1,000 lines** (the stand-in title; 64 KiB zeroed).

A `clzero` standing alone is three bytes, too short for a jump: it stays with the exception, 19 µs each in the same run. So does `rdpru`, by the same exception. The log's counts of emulated instructions in a title run will say whether they matter.

### 4.4 Idle-priority threads are throttled about tenfold

Twelve threads of integer work each took 0.82 s at every Windows priority from lowest to above normal, and 8.4 s at `THREAD_PRIORITY_IDLE`: Wine gives those threads macOS's background class. The layer's own workers run below normal, which costs nothing here. A title thread that asks for idle priority is given lowest on a Mac (`LARP_IDLE_THREADS=1` passes idle on).

### 4.5 A mesh program's output stores stand together

Apple's Metal compiler died while compiling the mesh stage of the title's G-buffer mesh pipelines (`MTLCompilerService`, a null pointer in its register allocator), D3DMetal marked those pipelines no-ops without a word to the layer, and each death also failed whatever else the shared compiler service was compiling: 7,314 of the pipelines of one world load were lost and the world stayed empty.

The cause was the order of the translator's own output: it widened an f16 half (`legacyF16ToF32`) between the stores of two channels of one output element. Metal's DXIL converter makes one vector write of an element's channel stores, where the first of them stands, so the widened value was used before it existed, and the compiler died of it whenever the pixel shader read the element (never with a pixel shader that reads nothing, which is why a mesh program alone always compiled). The translator now computes every value first and then stores, an element's channels side by side (`crates/larp-shader/src/emit/lower.rs`; found by Ahmet-Dedeler, Marvisak/VIctory#1128, and fixed the same way in VIctory-macOS). With a pixel shader that reads all a mesh program hands on (`LARP_TRANSLATE_PS=reads` for `larp translate --pipelines`), 468 of the archive's first 1,241 mesh programs killed the compiler before and none after; a title run makes its about 80,000 listed pipelines with no compiler crash. Every translated mesh and vertex program changes, so caches are rebuilt once on every host.

### 4.6 A mesh program's outputs in the order Metal counts smallest

A Metal mesh shader's outputs for one thread group may take 32,768 bytes, by Metal's own count, which is not D3D12's. D3D12 counts the components. Metal lays a vertex out as a struct: the position's 16 bytes, 16 more if there is any clip distance, then every other element in the order the shader declares them, each taking four bytes a component and starting at a multiple of its own size, so an `xyz` element after an `xyzw` one costs up to 8 bytes of padding and the same elements take more or fewer bytes by their order. halfwave50 measured the rule with a probe (VIctory-macOS, `victory-shader/src/emit/mesh_size.rs`); it gives every total D3DMetal printed for this title here.

520 of the archive's 8,765 mesh programs are over the limit as the console declares them (33,280 to 43,008 bytes, all with 128 vertices), the characters' clothing among them: D3DMetal refused their pipelines (`Total mesh size (N) exceeds the maximum mesh size allowed (32768)`), 1,109 of a run's 88,730, and dropped their draws without a word to the layer, so clothes were black or missing. Only the order of the elements counts, not their registers, and the stages are linked by semantic and register. So on a Mac the translator declares the outputs of a mesh program that is over the limit in the order in which they are smallest, and changes nothing else: not the registers, not the pixel shader, and no program that fits (`crates/larp-shader/src/emit/mesh_size.rs`, set by `larp_shader::emit::set_host_counts_as_metal`; other hosts get the console's order as before). 377 of the 520 programs fit so; a run's refusals went from 1,109 pipelines to 282, and the clothing is drawn. What is left is in 7.2.

### 4.7 Microsoft's HLSL compiler

The layer compiles a few shaders of its own from HLSL at run time. Wine's `d3dcompiler_47` (vkd3d-shader) refuses two of them: the indirect arguments' clamp (`Store to indexed TGSM`) and a pass of host ray tracing (`Load4 is not defined on RWByteAddressBuffer`), which then stays off. With Microsoft's DLL in the prefix both compile (`tools/macos/get-d3dcompiler.sh`, section 1).

### 4.8 Metal compiles on every core

The layer makes the title's listed pipelines on a dozen threads, and under D3DMetal each ends in Metal's compiler, which runs only a few compilations at once unless the device's `shouldMaximizeConcurrentCompilation` is set: 12 of 16 workers stood waiting for their turn. `larp.sh` loads a small library into the Wine process that sets it on the system's default device, which is D3DMetal's (`tools/macos/metal-compile.m`; `LARP_METAL_COMPILE=off` leaves Metal alone). The compiler service then used about 14 cores, and a first run's listed pipelines were made in minutes. A later run finds Metal's compiled functions in its cache: about 80,000 pipelines in 32 s.

### 4.9 Smaller things

- **Key-cap fonts.** Wine's Tahoma has no arrows and none of the faces asked for the Enter and Backspace signs exists on a Mac; Lucida Grande, Arial Unicode MS and Apple Symbols are asked for now.
- **Two views of one buffer in one shader.** On D3DMetal a raw load does not see what the same thread just stored through a typed view of the same buffer (the typed view is a texture over the buffer to Metal); the memory itself holds what was stored. One test reads the memory back by copy there. A title program that stores typed and loads raw from the same memory in one invocation would read stale data.
- **Thread placement** binds nothing on a Mac (Wine shows all cores alike); macOS places threads itself.

### 4.10 Game pads

Wine's HID bus leaves game pads to SDL (the SDL2 2.32.10 this Wine carries), and what SDL reports as a game controller is what XInput, and so the layer, sees. SDL on a Mac takes a pad from Apple's GameController framework when that framework says it supports the pad's HID device, and from IOHID itself otherwise. Two things went wrong with the pad tried here, a GameSir G7 Pro on USB, and `larp.sh` now handles the second:

- **Plugged in, the pad speaks the Xbox protocol** (3537:109c, a vendor-specific interface, class ff/47/d0). macOS has no driver for it there: no HID device, no controller in the GameController framework, and no pad in any XInput slot under Wine. When a host began the Xbox protocol with it over USB (an SDL2 built with libusb, tried outside this repository), the pad came back as an ordinary HID gamepad (3537:1022: six axes, fifteen buttons, a hat) and stayed one until it was unplugged: through a USB reset and through minutes with nothing reading it.
- **As a HID gamepad the framework claims it and then shows no controller.** SDL therefore reports no joystick at all and XInput sees none. With `SDL_JOYSTICK_MFI=0` SDL takes the pad from IOHID, as a joystick whose buttons it does not know; with a mapping for it (the community table's, `tools/macos/pads.txt`) it is a game controller, and Wine shows XInput a pad in slot 0.

`larp.sh run` looks before it starts Wine (`tools/macos/pads.m`): when the Mac has a HID game pad and the GameController framework shows no controller, it sets `SDL_JOYSTICK_MFI=0`; otherwise SDL is left as it is, so pads the framework does show come as before. `LARP_PADS=hid` or `mfi` decides without looking, and `larp.sh pads` prints what a run would find, with each pad's identifier for a mapping. Mappings come from `tools/macos/pads.txt` and, if the file is there, `gamecontrollerdb.txt` in `LARP_MACOS_HOME`.

With that the title's start screen was answered from the pad and its first scene played with it (sticks and A, by hand). Not checked: the other buttons one by one, the triggers' sides, and rumble. A pad still in its Xbox mode is not found; unplugging puts this one back there (7.4).

## 5. Switches

| Variable | Default | |
|---|---|---|
| `LARP_PATCH_MASKED` | on under Rosetta | `0` leaves the stores of 4.2 alone; `1` replaces them on any host |
| `LARP_PATCH_ZERO_LOOPS` | on under Rosetta | `0` leaves the zeroing loops of 4.3 to the exception; `1` replaces them on any host |
| `LARP_IDLE_THREADS` | unset | `1` passes a title thread's idle priority on (4.4) |
| `LARP_UNKNOWN_BUILD` | unset | `1` runs a title the layer has no tables for; only for the stand-in title of `smoke.sh` |
| `LARP_RESOLUTION` | `1920x1080` in `larp.sh` | the title's output size; `title` for its own |
| `LARP_METAL_COMPILE` | `max` in `larp.sh` | `off` leaves Metal's compile concurrency alone, `observe` only reports it (4.8) |
| `LARP_PADS` | `auto` in `larp.sh` | `hid` has SDL take game pads from IOHID (`SDL_JOYSTICK_MFI=0`), `mfi` leaves them to the GameController framework; unset, `larp.sh` looks and chooses (4.10) |
| `LARP_METAL_PROFILE` | unset | a file for the card's time by kind of work (6.3) |
| `LARP_DISPATCH_STATS` | unset | a file for the dispatches by host pipeline (6.3) |
| `LARP_PIPELINE_STATES` | unset | a file, or `stderr`, for a line per graphics pipeline before the host is asked (6.3) |
| `LARP_INPUT_LIVE` | unset | a file whose added lines are played as pad steps (6.1) |
| `LARP_MACOS_HOME`, `WINE`, `WINEPREFIX` | see section 2 | where things are |

`WINEMSYNC=1` (Mach semaphores for Wine's waits) and `ROSETTA_ADVERTISE_AVX=1` (Rosetta runs AVX2 but only says so when asked) are set by the scripts.

## 6. The title on this Mac

Build 1.0.2.1 as Series X, on the Mac at the top, 1920x1080 unless said. All of it is one day's runs: numbers to steer by, not a benchmark.

### 6.1 Running it with nobody at the keyboard

A run's picture and its pad can be had from files, which is how everything below was measured (this shell may not take screenshots, and the title's window takes no synthetic keys):

- `LARP_CAPTURE=<folder>` writes `frame-<n>.png` at every frame whose number is a power of two, and at the next frame whenever a file `now` is made in the folder.
- `LARP_INPUT_LIVE=<file>` plays pad steps as lines are added to the file: `press A`, `press A 3000` (held three seconds), `down A`, `up A`, `stick l 0 1`, `trigger r 1`, each with an optional `+<seconds>s` ahead of it.

The title stays on its dark first screen until the layer has made the listed pipelines (the frame line's `being made` count at 0), then takes A. The opening scene plays for minutes; a press of A shows its skip prompt and holding A for three seconds skips it into the first playable scene. `LARP_SKIP_INTRO=1` and `LARP_SKIP_BINK=1` take the movies before that away. `tools/macos/bench.sh` does the start by itself and measures the opening scene.

From a start to the world: about a minute with warm caches (the listed pipelines 32 s, then the load), about nine minutes when every shader must be translated and compiled again (a change of the translator, another `D3DM_` switch).

### 6.2 Frame rates

| Scene | Setting | Frame rate (median) | GPU |
|---|---|---|---|
| Opening scene | 1920x1080 | 23.6 to 24.0 fps | 96% |
| Opening scene | 1280x720 | 29.2 fps | 95% |
| Opening scene | 1920x1080, `--console series-s` | 29.4 fps | 93% |
| Opening scene | no host ray tracing (`D3DM_SUPPORT_DXR=0`) | 30.5 fps, **nearly black picture** | 93% |
| First playable scene, standing still | 1920x1080 | 19.3 to 21.2 fps, about 5,000 draws a frame | 98 to 100% |

(Opening scene with `LARP_FRAME_RATE=60`, the frame lines from 8 s to about 70 s after the world's first; the playable scene with the title's cap of 30.) The GPU is the limit at 1920x1080: no thread of the process is busy more than 40% of the time, and the layer spends 4 to 5 ms of a frame preparing submissions. Going from 1920x1080 to 1280x720 takes 8 ms off a 42 ms frame, so about two thirds of the GPU's frame does not depend on the picture's size. Where the GPU has room (the opening scene at 1280x720 without ray tracing, 34.7 fps at 84%) the title's own frame under Rosetta is what is left, about 29 ms.

The frame rates of the playable scene at other sizes are not in the table: those runs ended in the GPU errors of 7.1 before they could be measured.

### 6.3 Where the GPU's time goes

A Metal System Trace attached to the running title (`xcrun xctrace record --template 'Metal System Trace' --attach <pid> --time-limit 6s`, then `xctrace export`) gives the card's busy time by channel: **compute 614 ms a second, fragment 117, vertex 57**. The title's frame is compute work first: about 2,400 dispatches a frame through about 770 pipelines, most of them a few 32- or 64-thread groups, and about 500 barrier calls with global barriers between them, each an ordering the card must keep. By what the programs are (their names in the title's shader archive): 630 indirect dispatches a frame of 242 per-material `CS_RaytracingResolve` programs, then imposters, particles, strands, skinning, culling and a small neural network's operators, and some thirty screen-sized passes.

Two tools say more than the channel:

- `LARP_METAL_PROFILE=<file>` (`tools/macos/metal-profile.m`, loaded by `larp.sh`): the card's time by kind of work, from Metal 4 timestamps around every compute encoder, every change of kind inside one, and every render encoder's vertex and fragment stages. It puts a barrier at each of those places so that the timestamps mean what they seem to (the file's head says what was measured about them), which makes the run slower (14 fps where a plain run has 24): its sums compare kinds of work, they do not add up to a plain frame. In the opening scene: compute dispatches 32 ms of the 49 ms a frame it accounts for, fragment stages 7.5, copies 3.5 (3,800 of them), vertex stages 3.3, acceleration structures 2.6. Of the compute time, the `CS_RaytracingResolve` programs are about a quarter and no other role is over 3%: it is the number of small dispatches, not one costly program.
- `LARP_DISPATCH_STATS=<file>`: the layer's count of dispatches by host pipeline (threads per group, direct, indirect, groups). Metal's pipelines have no names; one of the profile's is found in this file by those numbers, and its program's name by the hash.

`LARP_PIPELINE_STATES=<file>` (or `stderr`) writes a line for every graphics pipeline before the host is asked for it, with the pixel shader's hash as D3DMetal prints it: with one worker (`LARP_PRELOAD=1 LARP_PRELOAD_THREADS=1`), what the host says after a line is about that pipeline. `larp translate <archive> --pipelines` takes `LARP_TRANSLATE_STAGES=ms`, `LARP_TRANSLATE_TRACE=1` and `LARP_TRANSLATE_PS=reads` for the same question without the title.

## 7. Open problems

### 7.1 GPU page faults and hangs end a run

D3DMetal's log shows command buffers that end with `kIOGPUCommandBufferCallbackErrorPageFault` (a shader touched memory that is not mapped) or `kIOGPUCommandBufferCallbackErrorHang` (one ran too long); the buffers in flight with it are discarded as `InnocentVictim`. After the second such error macOS answers every later commit of the process with `SubmissionsIgnored`: the title goes on at its full frame rate with a black picture and an idle GPU, or the layer waits for a fence that never comes (`stall: no frame begun for 20 s`, then the title's own watchdog). Of 24 runs that reached the world (the measuring runs of section 6 among them), 12 had a page fault or a hang and 5 stood still; the playable scene ended this way in each of its runs at 1280x720, 1664x936 and 2560x1440 (one each), and in one of three at 1920x1080.

What is known about the cause:

- The hangs are in **indirect compute dispatches**. `LARP_METAL_PROFILE` writes the work of a commit that ends so, in order, with what each stretch took (6.3): in three hung commits the first stretch without an end was an indirect dispatch of 64 or 128 threads a group among the title's meshlet culling programs (`CS_BatchCullMeshlets`, `CS_BatchCullPreSkinnedMeshlets` and the argument programs around them, found by their group sizes and counts in `LARP_DISPATCH_STATS`), or a run of small dispatches right behind the frame's first screen-sized pass. Which program a page fault is in has not been caught.
- It is not the barriers' visibility: every one of the 231,295 barriers D3DMetal recorded in a run asked for `MTL4VisibilityOptionDevice`, so what a program writes ahead of an indirect dispatch is flushed for it.
- `D3DM_BOUNDS_CHECK=1` changes nothing: a run with it had three hangs and a page fault.
- A translated loop is left after 2^20 turns a lane (`crates/larp-shader/src/emit/mod.rs`, `loop_limit`), which in a dispatch of many groups is seconds on the card: a loop whose count comes from data the host has not got, or a value the two 32-lane halves of a console wave do not share, would look exactly like this. The diagnostics build names such loops (`LARP_LOOP_REPORT=1`) and can lower the limit (`LARP_SHADER_LOOP_LIMIT`); that is the next thing to run.

### 7.2 Mesh programs over Metal's output limit in any order

143 mesh programs are over Metal's 32,768 bytes even in their smallest order (4.6), at 260 to 292 bytes a vertex against the 256 that fit: 282 of a run's pipelines are still refused, and their draws dropped. They are variants of the character, mirror-reflection and lit-transform families (`PedTransform*Fire`, `*_Decals`, `MirrorReflectionPedTransform*`, `TransformLit`), not the common ones. What each needs, counted over the 173 such pairs of mesh and pixel program in a run's pipelines:

- **119 fit once the outputs the pixel shader never reads are left out.** That takes a mesh program translated for the pixel shader it is paired with (the layer translates each program alone today), as VIctory-macOS links them (`victory-shader/src/emit/lower/mesh.rs`).
- **43 more fit when the unread channels at an element's ends are trimmed too**, which both stages must then declare alike.
- **11 need more** (`TransformLit` with `TexturedDeferred`): they fit without their clip distances, which cost 20 bytes a vertex. VIctory-macOS leaves out the distances such a program writes as constants that never clip.

### 7.3 Pixel shaders that read a triangle's corner values

164 pixel shaders use `attributeAtVertex`, which Metal's converter does not take (`Failed to compile fragment function`, no more is said): 330 pipelines, among them the cascaded shadow passes and the trail maps. Every one of the 164 fails in every pipeline, and no pixel shader without the operation fails so.

### 7.4 Smaller

- A game pad that speaks only the Xbox protocol on USB (a GameSir G7 Pro when plugged in, 4.10) is not found: macOS has no driver for it, and nothing in the repository starts the protocol with it, which is what moved this pad to its HID mode. Which step of that does it (opening it, claiming its interface, the first packet) is not known.
- 29 compute programs met after the opening scene do not translate (`malformed shader: no DXIL part`); what they are has not been looked at.
- `LARP_CARD_TIMES` has only zeros here (section 3), and the one run with it stood still twelve seconds into the world.
- With `D3DM_MTL4=0` host ray tracing refuses structures (their host size is larger than the range the title gave) and the one run stood still.
- Under the profile of 6.3 about half of the timestamp pairs are not answered inside their commit's time and are left out.

## 8. Not checked yet


VIctory-macOS, whose translator and GPU host share ancestry with this layer's, documents these differences of D3DMetal and Rosetta; none has been checked against larp's code:

- 64-bit atomics on typed resources are reported but left texels at zero there (the title's alpha prepasses use them).
- Depth bounds are reported but not applied; a sample's bias is ignored in compute shaders.
- `R32G32B32` typed buffer views read as `R32G32`; `R10G10B10_XR_BIAS` and the packed 2-byte formats are refused in castable format lists.
- Metal ends a draw whose pixels run long (about 50 ms), and a queue ignores work after its second such end (7.1 is the second half of that).
- Submissions racing a new view heap's fill lost their views.
- Buffer views are by element (section 3): whether D3DMetal takes one that ends past a buffer's first 4 GiB, as vkd3d-proton does and Microsoft's runtime does not, is not known.
- Reserved (tiled) buffers stay off under Wine (`LARP_WINE_NO_SPARSE`), as on Linux; D3DMetal reports tier 2 and they may work.
- Controllers (Wine's bus and SDL), the window and full screen, audio, and the upscalers' Windows libraries (MetalFX behind D3DMetal's DLSS interface, `D3DM_ENABLE_METALFX`, would let the title render smaller for the same output).
- Play past the first scene.

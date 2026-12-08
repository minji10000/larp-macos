# macOS (Apple silicon): status and how to run

larp is a Windows program. On a Mac it runs as one: the Windows build under **CrossOver's Wine**, its x86-64 code (the title's with it) translated by **Rosetta 2**, and D3D12 provided by Apple's **D3DMetal** on Metal. Nothing of the layer is native macOS code.

> **Status: the title runs and can be played, at up to 3840x2160 with MetalFX upscaling and generated frames ([4.22](#422-metalfx-in-dlsss-place-generated-frames-and-the-displays-own-pixels)).** Build 1.0.2.1 boots, shows its menus, plays its opening scene and its first playable scene, where a run of nine minutes had no GPU error at 28 to 29 fps at 1920x1080 on the Mac below. That is with host ray tracing off, which is how `larp.sh` starts it: what the sun does not reach is then lit by one ambient light of the layer's in place of the title's traced light ([4.17](#417-an-ambient-light-where-no-host-ray-tracing-runs)), flatter than the title's own and without its coloured bounce. With host ray tracing on the picture is right, and on a Wine whose loader has no code signature the GPU faults within minutes, after which macOS ignores what the title submits ([7.1](#71-host-ray-tracing-faults-the-gpu)); the layer then makes its queues again and the title goes on ([4.21](#421-queues-the-system-stops-listening-to-are-made-again)), so a fault costs frames where it cost the session. **With a signed loader no fault has been seen at all** ([4.23](#423-a-signed-loader-and-what-its-absence-costs): eighteen starts, and thirty minutes with every ray traced, on one afternoon): `tools/macos/own-wine.sh` makes a signed copy of the Wine, and it is the first thing to do. The world's start was not safe either way: of eight runs without host ray tracing, three failed there (7.2), in the two ways 4.21 is for. Of six starts with it since, all six were still running two and a half minutes into the world, one of them on its second set of queues.

Measured on: MacBook Pro M4 Max (12 performance + 4 efficiency cores, 40 GPU cores, 128 GB), macOS 27.2.1, CrossOver Wine 26.3 (Wine 11.0), D3DMetal 4.0 beta 3.

---

## 1. What you need

| | |
|---|---|
| Homebrew packages | `rustup`, `llvm`, `lld`, `mingw-w64` (the cross toolchain; Xcode's command line tools for the DXC helper) |
| Rust | the toolchain `rust-toolchain.toml` pins, with `rustup target add x86_64-pc-windows-gnullvm` |
| A Wine that D3DMetal works with | CodeWeavers' CrossOver Wine built from source, with Apple's D3DMetal (Game Porting Toolkit, `redist/lib`) copied over its `lib`. Stock Wine does not work with D3DMetal. The scripts look for `target/wine-cx/bin/wine` here, then `~/Library/Application Support/larp-macos/wine-cx`, then the one a [VIctory-macOS](https://github.com/pragyaangaur/VIctory-macOS) checkout's `setup.sh` built (`~/Library/Caches/victory-macos/target/wine-cx`); `WINE=<path>` names another. That project's build also carries two Wine patches worth having (a faster memory-view lookup in `wineserver`, and thread creation that skips Metal's mappings). Whichever it is, sign its loader: `tools/macos/own-wine.sh` (4.23). |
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

The same and the rest (ray tracing on, stopping a run, reading its log, the fault tools, a pull of upstream), each with what it does: [macos-commands.md](macos-commands.md).

`larp.sh` keeps what a run makes outside the checkout, under `~/Library/Application Support/larp-macos` (`LARP_MACOS_HOME`): the Wine prefix, `cache/` (translated shaders, compiled pipelines) and `data/` (saves, settings). It starts a title at the output size of the settings menu's row "Resolution" (`F10`), at 1920x1080 where that says default, and at `LARP_RESOLUTION` where you set one (`title` for the title's own 3840x2160); it offers Apple's NGX core to Wine so that the menu's upscaler rows work (4.22), keeps the Mac awake for the run, and ends a title left over in the prefix first.

Results on the Mac above:

- **Tests:** 1,143 passed, 0 failed, 50 ignored (2026-12-08, on upstream 447b9cb1); the five ignored hardware tests that apply (`every_rebound_stride_table_lives_until_the_list_is_released`, `page_boundary_shader_cache_replays_dispatch`, `readback_write_ranges_on_hardware`, `wait32_mask_on_guest_queues`, `shader_page_boundaries_dispatch` with `--features host`) passed when they were last run, on an earlier base.
- **Smoke:** the stand-in title is loaded, patched, bound and run to its end.

## 3. What the host offers

D3DMetal 4.0 beta 3 on the M4 Max, as a D3D12 device: feature level 12_2, shader model 6.8, **enhanced barriers**, `ID3D12Device14` and `ID3D12GraphicsCommandList10`, mesh shaders, ray tracing tier 1.1, tiled resources tier 2, resource binding tier 3, GPU upload heaps, wave size 32, 64-bit atomics reported, a view heap of 2,359,296 descriptors made, a memory budget of 110 GB. That is everything the layer's host device asks for. It is not `ID3D12Device15` and has no `D3D12_OPTIONS22`, so buffer views are made by element, as under vkd3d-proton.

The adapter calls itself "AMD Compatibility Mode" with AMD's vendor id. The layer does not take it for an AMD card on a Mac (the `amdxc64` workaround is for AMD's driver), and the start-up advisor (NVIDIA shader heap, memory profile) is skipped there.

D3DMetal's own switches, for experiments: `D3DM_SUPPORT_DXR=0` (no ray tracing: the title's picture is then nearly black, its lighting comes from it, which is what the ambient light of 4.17 stands in for), `D3DM_BOUNDS_CHECK`, `D3DM_VENDOR_ID`, `D3DM_ENABLE_METALFX`, `D3DM_MTL4` (`0`: Metal 3 in place of Metal 4; the one title run with it stood still in the world), `D3DM_MAX_FPS`, and `MTL_HUD_ENABLED=1` for Metal's frame-time overlay.

A pipeline's cached blob has no bytes here (`GetCachedBlob` succeeds with a null pointer and a size of 0), so the layer keeps no pipeline blobs on a Mac and its warm manifest passes nothing over; what makes a second start fast is Metal's own cache. The GPU takes the other zero than the layer's baseline translation for `max` and `min` of +0 and -0, as WARP may: two hardware tests of upstream's `LARP_HOST_FLOAT` forms failed on it. Upstream took those forms out again for v1.2.5 (they are to return in v1.3.0), and the commit that let the two tests pass here went with them; it is kept on the branch `backup/macos-before-355755b` (d075ff2) for then.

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

520 of the archive's 8,765 mesh programs are over the limit as the console declares them (33,280 to 43,008 bytes, all with 128 vertices), the characters' clothing among them: D3DMetal refused their pipelines (`Total mesh size (N) exceeds the maximum mesh size allowed (32768)`), 1,109 of a run's 88,730, and dropped their draws without a word to the layer, so clothes were black or missing. Only the order of the elements counts, not their registers, and the stages are linked by semantic and register. So on a Mac the translator declares the outputs of a mesh program that is over the limit in the order in which they are smallest, and changes nothing else: not the registers, not the pixel shader, and no program that fits (`crates/larp-shader/src/emit/mesh_size.rs`, set by `larp_shader::emit::set_host_counts_as_metal`; other hosts get the console's order as before). 377 of the 520 programs fit so; a run's refusals went from 1,109 pipelines to 282, and the clothing is drawn. What is left is in 7.3.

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

With that the title's start screen was answered from the pad and its first scene played with it (sticks and A, by hand). Not checked: the other buttons one by one, the triggers' sides, and rumble.

Unplugging puts this pad back in its Xbox mode, so each time it is plugged in again nothing finds it. `larp.sh` therefore begins the Xbox protocol itself before it looks for pads (`tools/macos/pad-wake.c`, built where the Mac has libusb, `brew install libusb`): for every USB device whose first interface is the protocol's (class ff/47/d0) and that no driver holds, it sets the configuration macOS left unset, claims the interface and sends the protocol's power-on packet (`05 20 00 01 00`). The pad answers with its announcement and leaves the bus; a second or two later it is back as the HID gamepad, which `larp.sh` waits for (up to four seconds). That sequence moved the pad on 2026-12-06 and on 2026-12-07 from a probe outside the repository, and the tool in the repository moved it three times on 2026-12-07 (`woken 3537:109c`, the HID gamepad on the bus a second and a half later). `LARP_PAD_WAKE=0` leaves pads alone.

**A pad plugged in while the title runs.** The same tool stays beside the title (`pad-wake --watch <pid>`, started by `larp.sh run` and gone with the process it watches, which is the launcher's own: Wine and then the title run in it. It ignores a hangup, as the launcher's `caffeinate` does: until 2026-12-08 both ended when the terminal a title was started from was closed, and that title ran on with neither): once a second it looks at the bus, and it begins the protocol with every such pad that has lain there for three seconds, so a pad unplugged and plugged in again, or plugged in for the first time after the start, becomes the HID gamepad without anyone's doing. The three seconds are what the pad needs: begun with in the first second after it was plugged in, it took the configuration and the packet, said nothing on its interrupt endpoint, stayed in its Xbox mode, and answered no later packet either, nor after the device was enumerated anew, until it was unplugged (2026-12-07; every time it had lain on the bus for some seconds first, it moved). From the HID gamepad on nothing of ours is needed: Wine's SDL takes a HID pad that arrives as it takes one that was there (a pad begun with by hand while the title ran was in XInput's slot 0 at once), and the layer asks XInput about its empty slots once a second. One thing is decided only at the start, and Wine's SDL cannot be told again: whether it takes pads from IOHID itself (`SDL_JOYSTICK_MFI=0`). With no HID pad on the Mac at the start there is nothing to decide by, so `larp.sh` takes the way of the last run that had one (kept in `pads-route` in `LARP_MACOS_HOME`); on a Mac that never had one, a pad the framework claims and does not show is found only by the next start.

### 4.11 Lists of one call are sent one by one

The layer sends a submission's lists to the host queue in one `ExecuteCommandLists` call and rests on their order: an upload ahead of a list, the fills of a list's prelude, a record the CPU wrote and the indirect execution that runs by it, the copies behind a list. Every Windows driver runs the lists of a call one behind the other. Metal 4 runs passes side by side unless a barrier orders them, and D3DMetal orders a list behind an earlier list of the same call only where a barrier in the reading list names the kind of work that wrote: with a copy into a buffer in one list (behind a dispatch of the same list) and a dispatch and an indirect dispatch reading that buffer in the next, the second list read the bytes of the round before in 192 to 199 of 199 rounds with no barrier, with the title's barrier from compute to execute-indirect, and with a UAV barrier alike. With a barrier from copy, or from everything, never; and never across two calls, whatever the lists held. Across queues a queue's `Wait` for the other's fence orders as it should (0 of 199 with it, 199 without).

So on a Mac each list goes to the queue in a call of its own (`crates/larp-gpu/src/host.rs`, `run_lists`; `LARP_LISTS_TOGETHER=1` sends them together). The measurements are a small D3D12 program's, run under Wine (`tools/macos/probes/order`). Null views, reads and stores past a view's end, and root views at address 0 or past their buffer's end were tried the same way, as DXBC and as DXIL: D3DMetal gives zeros and drops the stores, as Windows drivers do.

### 4.12 Every ray-tracing structure in a buffer of its own

D3D12 does not say how large a build's destination is. D3DMetal makes the Metal structure of a build as large as what is left of the D3D12 buffer from the destination on. The layer builds the title's structures where the title allocates them, in blocks of structure memory the layer made as buffers (the arena's block is 500 MB and holds thousands), so every Metal structure lay over all those behind it in its block: of 7,071 alive in one run, 6,967 lay over part of another, the first 524,271,616 bytes at offset 0x4000 (`tools/macos/metal-accel.m`, a library for the title's process that notes where D3DMetal makes each structure).

On a Mac a build or copy of the title's therefore goes into a buffer of the layer's made for it alone, of the size the host asks, and the title's address names it as before (`crates/larp-gpu/src/rt.rs`, `own_buffers`; `LARP_RT_SHARED=1` builds in the title's blocks there too). No structure lies over another then. It did not end the faults of 7.1.

### 4.13 The layer's memory in heaps picked by thread

Rust's allocator on Windows is the process heap. Wine's heap serves blocks up to 32 KB from bins a thread takes without a lock, but every bin refill, every larger block and every resize takes the heap's one critical section. The shader translator allocates in its inner loops (the search for whether two lane conditions can meet, `structure.rs` `meet_in`, keeps every dead end in a set), so on a first start the pipeline workers stood in that lock: of 64 translator threads sampled, 38 were in `RtlEnterCriticalSection` under `RtlAllocateHeap`, `RtlFreeHeap` or `RtlReAllocateHeap`; each worker ran about a third of the time; 16 threads translated more slowly than 12.

Under Wine on macOS the layer therefore allocates from one of 32 heaps of its own, picked by the calling thread's id, and a block remembers its heap in the 16 bytes before it (`apps/larp/src/heaps.rs`; `LARP_HEAPS=process` keeps the process heap, `LARP_HEAPS=striped` asks for the heaps on any host). Every other host is untouched: the choice is made at the first allocation and the calls go to the layer's allocator there, which since upstream's #2100 is mimalloc (`LARP_HEAPS=mimalloc` asks for it on a Mac too; it has per-thread heaps of its own and may do as well or better here, which is not measured yet).

Measured with `larp translate` on the 244 `CS_RaytracingResolve_b1139868` programs of the title's shader archive (`LARP_TRANSLATE_ONLY`, M4 Max, quiet machine):

| | 12 threads | 16 threads |
|---|---|---|
| process heap | 123.0 s | 135.8 s |
| heaps by thread | 57.3 s | 51.5 s |

One thread alone takes the same time either way (16 programs: 19.3 s and 19.4 s).

### 4.14 A wait for the card reads its fence again

The layer waits for the card by arming an event at a fence value (`SetEventOnCompletion`) and waiting for the event with no end. Under D3DMetal 4.0 beta 3 a fence can reach its value without the event ever being set: two other ports of this layer found it and read the fence again for it. VIctory's wait says so in a comment, as 3r1 MetalBridge's `graphics-wave13.9.4-fence-wait.patch` carries it: "Under D3DMetal a submission can complete without setting its event (`pragyaangaur/VIctory-macOS#50`), and an `INFINITE` wait then hangs the run"; it polls every second, and 3r1 every 8 ms. MacBox GDK (`gdk-gpu/src/host.rs`, `Host::wait_for`): "Under D3DMetal a submission's work can finish without its event ever being set". A wait like the layer's then stands for good with nothing said by the card, which is how two runs here ended: `stall: no frame begun for 20 s` with the relay thread in `CardWait` and no GPU error (7.2).

So under Wine on macOS every such wait (`fence_reached_within` in `crates/larp-gpu/src/host.rs`: the relay, a submission waited for at once, a synchronous submission, the read-backs, the card's clock) wakes every 2 ms, 16 ms once it has waited 128 ms, and reads the fence itself; the event only wakes it sooner. The log counts the times a fence had reached its value with the event not set (`card waits: a fence reached its value and its event was not set`). `LARP_FENCE_EVENTS=trust` waits for the event alone, as on other hosts.

### 4.15 A translated loop stops after 2^14 passes

The translator leaves a loop after a fixed number of passes (2^20 elsewhere), because a console loop whose count comes from data the host does not hold yet can run without end. VIctory-macOS measured on an M5 Pro with D3DMetal 4.0 beta 3 that Metal ends a draw whose every pixel runs longer than about 50 ms (`kIOGPUCommandBufferCallbackErrorHang`; a pixel's time, not the draw's; a compute dispatch of 29 s was not ended, which agrees with `order.exe kill` here), and that "one lane's 2^20 passes took 60 to 195 ms on an Apple M5 GPU, where 2^14 take 1 to 3 ms". On a host that counts as Metal the limit is therefore 2^14 (`lower::LOOP_LIMIT_METAL`), as in that project and the native ports built on it. It is part of the translation and of its cache's key.

### 4.16 Mesh pairs over Metal's limit are pruned, or refused by the layer

D3DMetal makes a mesh pipeline whose outputs Metal counts over 32,768 bytes and fails only when Metal first compiles it for a draw (283 lines of "Total mesh size ... exceeds the maximum mesh size allowed" in one run). VIctory-macOS traced a world start that never completes, with no GPU error, to the submission that holds such a pipeline's indirect mesh draws (its #172) and refuses them in the layer; MacBox GDK does the same. So here, on a host that counts as Metal, a mesh program over the limit by Metal's layout (`emit::mesh_metal_bytes`) is linked against its pixel stage with upstream's open pull request #1597 (the outputs the pixel stage does not declare are left out), and a pair still over the limit is refused by the layer and its draws dropped (`pipeline/mesh_prune.rs`, `over_metal_limit`). D3DMetal sees none of them now. The linking fitted none: every refusal that was logged, the first three and each 50th, had not been pruned. Their pixel stages declare every output; what would fit them is in 7.3 and 9.

The size must be counted in the order of the program's elements, which the translated program's `PSV0` part has; its `OSG1` part has the same rows sorted by register. As first written the check read `OSG1`, so it counted every program that 4.6 had put in a smaller order as large as before and refused its pipelines too: 1,050 refusals a start in place of some 250 to 300, and the characters' clothing, which 4.6 had brought back, was black again in the runs made with that check, all on 2026-12-07 (found the same day from a pair counted at 34,816 bytes whose elements take 31,744). `mesh_link::psv_outputs` reads the elements now.

A pair over the limit whose pixel stage declares everything is then linked by what the pixel stage reads (7.3), and only what is still over after that is refused.

### 4.17 An ambient light where no host ray tracing runs

The title lights what the sun does not reach with probes it fills by tracing rays. With `D3DM_SUPPORT_DXR=0` those programs' dispatches are dropped, the program that resolves the probes (`CS_ScreenProbes_TemporalResolve_*`) reads what was never written, and rooms were black but for their windows.

`crates/larp-gpu/src/ambient.rs` is VIctory-macOS's stand-in for that light (its `victory-gpu/src/ambient.rs`, GPL-3.0-or-later, which came from Belobug's fork of VIctory). Right after the resolve's dispatch, in the same list, a compute pass of the layer's replaces the image it wrote (1280x720 at a 1920x1080 picture, R9G9B9E5 packed in 32-bit integers) with one light: the same everywhere in a frame, darker in creases and under objects, which it works out from the depth image the resolve read. After the title's last reflection pass of a frame (`CS_UpdateHistory`) a second pass of the same shader holds reflections to half of that light: without rays they are the unoccluded sky's on every glossy surface. The light's level and colour follow the sky dome the title draws for its reflections (`ps_sky_paraboloid_reflection`, 128x128): `0.36 * mean^0.4 + 0.05`, so night, dusk and noon each get a level that suits them.

The title's programs are found by the names in their shader containers, and the images at fixed places of the programs' tables, so it fits this shader build only; where a place does not hold what is expected the pass is left out and the log says `no ambient light: ...`. It changes no translation and no cached pipeline.

What differs from VIctory-macOS's: it is on by default on a Mac host and never records anything while host ray tracing is made; and the sky dome's mean is kept by a one-thread pass at the present, where the layer knows the dome's layout and brackets it (`barriers::bracket`), in three floats the light's pass reads, in place of 64 reads of the dome in each of its 921,600 threads.

Measured in the first playable scene at 1920x1080, same view (the window) in two runs: 27.1 to 27.6 fps without it, 27.8 to 28.2 fps with it, so its cost is inside the noise; no GPU error in either. It is a flat light: no colour from what it bounces off, no light from lamps, no shadow but the creases'. The estimate below took its place as the default.

`LARP_AMBIENT_FILE=<file>` names a file the layer reads twice a second, to switch the stand-in and tune it by eye in a running game: `off` or `on`, `mode constant` or `mode estimate`, `sky off` or `sky <gain> <least> <power>`, `level <l>`, `tint <r> <g> <b>`, `shade <s> <r> <n> <t>`, `reflect <part>`, `mix <mean part> <turn> <least> <most>`, `floor <share>`, one a line; what it does not name stays as the variables have it.

Switches: `LARP_AMBIENT=0` leaves the title's own output (`1` turns the stand-in on on any host without host ray tracing); `LARP_AMBIENT_SKY=off` or `gain,least,power`; `LARP_AMBIENT_LEVEL`, `LARP_AMBIENT_TINT=r,g,b` for the constant light; `LARP_AMBIENT_SHADE=strength,radius,near,tangent`; `LARP_AMBIENT_REFLECT=<part>` (0 leaves reflections alone).

#### The estimate from the frame

One light for the whole picture is flat: in a room by day every wall, the ceiling and a figure's back were lit alike, from nowhere. So the stand-in is now VIctory-macOS's second one by default (`crates/larp-gpu/src/ambient_estimate.rs`, from its `ambient_estimate.rs`, which came from avatarmanz's fork), and the constant light above is what it falls back on and what its floor is a share of (`LARP_AMBIENT=constant` for it alone).

The title keeps the light its visible surfaces send out, for its own screen traces (`CS_CacheScreenSpaceRadiance`, 640x360 at a 1920x1080 picture). Right after that program the layer averages the image in 64x36 cells and moves a slow mean of them toward this frame's. Right after the resolve, in the next frame, it places the cells in space by the depth image, sums at 160x90 points of the picture the cells' light as a mean and a direction per colour, and gives every texel of the light image what lies between the four points around it, turned by the surface's normal, a fifth of it the slow mean, darker in creases, and no less than a floor. Reflections are held to half of the light around the point seen. A window then lights a room from its side, and what the light bounces off colours it.

What it assumes: what is not on screen sends out what is. There is no occlusion but the creases'.

Settings chosen by eye on 2026-12-07 in the house of the title's second chapter, by day, from a fixed view switched between settings in the running game (`LARP_AMBIENT_FILE`: `mode`, `mix`, `floor`): the floor at 0.1 of the constant light (VIctory-macOS: 0.3, which left the room as flat as the constant light), and a texel's light turned 1.5 times by its normal within 0.15 to 3 times the light around (there 1.2, 0.2 to 2.5). Not looked at by night, nor in a room with no window or lamp on screen, where the floor is most of the light. In that room the frame rate stayed at the title's cap of 30 with either stand-in; a wait of the layer's stands behind each of its passes (4.18).

### 4.18 The luminance histogram's clear is waited for

The scene after the prison (a shop at night, with the title's flashback filter) and the open water after it were drawn all white, from their first frame and for as long as they lasted, at an unchanged frame rate and with no error in any log. It was not the ambient light of 4.17 (switched off, on and to nothing in the running scene: white each time), and dropping the scene's passes group by group (`LARP_PIPELINES_FILE`, `skip`) did not clear it.

It is the order of compute dispatches. The console's card runs a list's dispatches one after the other, and the title names no barrier between two that depend on each other. Metal 4 may run the dispatches of one pass at once unless a barrier stands between them, and D3DMetal makes those barriers of D3D12's only. With a barrier behind every dispatch (`tools/macos/metal-serial.m`, `LARP_METAL_SERIAL=each`) both scenes are drawn right, at a third of the frame rate (8.5 to 15 fps: some 4,500 dispatches a frame, many of a compute graph's small operations); switched in the running scene (`LARP_METAL_SERIAL_FILE`), the picture goes white within seconds without it and comes back within seconds with it. Barriers between passes alone (`add widen`) do not help.

Which dispatch: the layer can wait behind the dispatches of chosen programs of a running title (`LARP_PIPELINES_FILE`, `order`: a global barrier, compute before, anything after). Behind every dispatch that way the picture is back as well, so D3D12's barrier is enough. Behind the five programs of the title's exposure metering alone it is back; behind the other 745 compute programs of the scene, by groups (anti-aliasing, sky, lighting, post-processing), it is not. Of the five, one is enough and needed: `ClearHistogramDepthWeightedCS`, which zeroes the luminance histogram before `ComputeSceneHistogramDepthWeightedCS` adds the picture's pixels to it. Overlapped, the histogram loses what was added, the mean luminance comes out near nothing, the exposure goes to its greatest, and since the title lights with the exposure already applied, everything is white.

So on a Mac host what follows a dispatch of a program whose name begins with `ClearHistogram` waits for it (`pipeline.rs`, `WAITED_FOR`): one barrier a frame, and the open-water scene runs at 30 fps as before. That is one pair that was seen to break, not the console's order: other pairs of dispatches may overlap unseen (7.5).

### 4.19 The reflections' rays miss, in the layer's own programs

Without host ray tracing the dispatches of the programs that trace rays are dropped (`rt::structure`). What the title does for a ray that hits nothing is then not done either: its program that shades misses gets no rays. Water seen from above showed it: far off, where the title finds the reflection in the picture itself, it was drawn; near the camera, where the reflected ray leaves the picture, it was black, from the boat to a ragged line half way up the lagoon.

Two ways to let the rays run and miss did not hold. Host ray tracing with nothing built (`D3DM_SUPPORT_DXR=1`, every query against an empty top level) faulted the GPU in the world's first frames, two page faults and four hangs before the picture stood still: so the faults of 7.1 need none of the title's structures. And all 59 replacements that trace, each as a variant with no ray query (below), drew the water right but brought some thirteen page faults and five hangs in five minutes, which the queue survived, and then the title broke on a read of its own (0xc0000005, seven minutes in).

What holds: the six programs that trace the reflections (`RaytraceVBuffer_*`) alone as such variants. `apps/larp/build.rs` builds, for every replacement that names a `RayQuery`, a second container from the same source in which the query is a stand-in whose walk has no candidate and commits nothing (`shaders/replace/miss_query.hlsli`) and the counters' adds are left out: `target/shader-replace/miss/`. The compiler then drops everything behind a hit, and the container binds no structure, no instance array, no copy of positions and no counter, so it runs on a host with no ray tracing. With `LARP_RT_MISS=1`, which is what the layer takes on a Mac where host ray tracing is off and the variable is not set, it takes those six from there (`shader_replace::REFLECTION_TRACES`); `all` takes every variant, a list of hashes those.

In the boat scene the water is then drawn to the camera, with the sky in it and the boat's wake, and one run of five and a half minutes there had no GPU error. Nothing is ever hit: water and glass reflect the sky and nothing else, which indoors is what the ambient light's hold on reflections (4.17) is for.

### 4.20 Rays switched while the title runs, and the menu's Mac tab

Finding out which of the title's rays the card survives took a restart for every set tried (7.1), and with host ray tracing a start is itself a throw of the dice (7.2). So where D3DMetal is asked for ray tracing, each replacement program that traces rays is now made twice: as it traces, and as its miss-only variant of 4.19, a second host pipeline of the same root signature (`pipeline/host.rs`; the variant binds nothing the other does not). Which of the two a dispatch runs is asked at each dispatch (`HostPipeline::pso_now`), by a bit a program that is one of 64 in ten families (`shader_replace::TRACE_FAMILIES`: reflections, light probes, gathers, sun shadows, local light shadows, distant shadows, light cache shadows, the two screen shadow programs, the laser lights' shadow program, others). `LARP_RT_LIVE=0` keeps one form, as before.

A family is switched from two places: a line `rays <family> traced`, `miss` or `auto` in `LARP_PIPELINES_FILE`, and the settings menu (`F10`), which under Wine on macOS has a tab **Mac**, second in its strip. The tab is in the menu's new look, not in its classic panel (tabs Picture, Controls, Untested). On a Mac the new look is therefore what the menu opens in unless its file keeps the classic style; `M` switches between the two, as does the row "Menu style" (the last but two of the classic panel's Picture page). Its rows:

| Row | Values | Takes effect |
|---|---|---|
| Host ray tracing | off, on | at the next start: D3DMetal takes its switch when the process starts, so `larp.sh` reads the row from the menu's file (`data/<title>/menu_style.ini`, `mac_ray_tracing`) before it starts Wine. `D3DM_SUPPORT_DXR` in the environment goes first, and the row then shows as fixed |
| Ambient light | estimated, constant, off | at once (the stand-in of 4.17, where it was wanted at the start); kept |
| one row for each family of rays | auto, traced, miss | at once; kept, and put in again at the next start. Shown only while both forms are made, that is with host ray tracing. `auto` is what `LARP_RT_MISS` says, which unset is now: the reflections' traces without host ray tracing, and with it the three programs of 7.1 (`faulting`). Where the Wine's loader is signed `larp.sh` gives `LARP_RT_MISS=0` itself, every ray traced ([4.23](#423-a-signed-loader-and-what-its-absence-costs)), as a choice of its own that leaves these rows free and what they keep in force |

With host ray tracing the ambient light now runs while the light probes' rays all miss, as it does without ray tracing, and leaves reflections alone whose rays are traced: so the sun's traced shadows and the reflections can be had with the stand-in for indirect light, which no start option gave before.

Seen (2026-12-08, upstream ec5e99e): in one run with host ray tracing and every family missing at the start, eight families were switched to traced, to miss and to traced again from the file, three seconds apart on one camera shot of the opening scene. The frames differ by a mean of 24 of 255 a channel between traced and miss, and by 5.5 between the two traced ones: the wooden floor's reflection of the room and the glass table come and go with the switch. That run had nine page faults in nine minutes with every ray a miss and was not ignored; the run before it, started the same way, was ignored after four page faults, three and a half minutes in. The menu itself this shell cannot see (it takes no picture of the screen, and `LARP_CAPTURE`'s frames are taken before the menu is drawn over them): the tab's place and its rows rest on the menu's tests (`a_macs_tab_is_second_and_names_start_options`, `every_family_of_rays_has_a_row_with_its_texts`) and on the user's word, who found the classic panel first, switched the style and then had the tab (2026-12-08). Which is why the new look is a Mac's default since.

### 4.21 Queues the system stops listening to are made again

After some GPU errors macOS answers everything a queue is given with `SubmissionsIgnored` (7.1): nothing runs any more, presents included, while the queue's fences still come and the device is not removed, so the title goes on at its full frame rate with a picture that no longer changes. VIctory-macOS found the state to be the queue's, not the device's, and makes a new queue then (its #178; 9 has what it measured). This is that remedy for this layer's three queues (`crates/larp-gpu/src/host/renew.rs`).

**The pulse.** At every present each queue (graphics, compute, copy) is given a list that copies a number from upload memory to read-back memory, and a signal of a fence of the pulse's own behind it. A signal that has come with its number not copied is a beat the queue did not run. One such beat is a command buffer the system ended, which the queue survives; three in a row are a queue that runs nothing. A beat costs the presenting thread about 20 µs on the title's first screen and 30 to 300 µs in the world (measured: 2 to 4 µs for the look, the rest for the three sends), and two runs of the deck, with it and without, had the same frame rate (21.6 and 21.0 to 22.0 fps).

**The renewal.** At that present, under the submission lock and with every flight landed, three new queues take the old ones' places; the fences are the device's and stay, and a value an old queue was still to signal and has not after half a second is signalled on the new one, so that no wait stands for good. The swap chain presents on the queue it was made with, so it goes too and the same present makes another for the window. The old queues are kept, never used again: every use of a queue in the layer is a reference into the set it was taken from. What the old queues did not run is lost: the frames from the first ignored submission to the third missed beat, and with them any copy into a buffer or texture the title does not write again. Renewals that are each needed again within two seconds are given up after four (`new ones do not run work either`), as are more than 256 in a run.

**A wait that does not end.** The other way such runs ended is no picture that stands still but a wait that does: after a fault a fence the layer waits for with no end never comes, no frame is begun, and twenty seconds on the title's own watchdog ends the run (7.2: `stall: no frame begun for 20 s` with the relay thread in `CardWait`). A wait for the card that has lasted twelve seconds is therefore ended by the waiting thread itself, which signals the fence (`fence_reached_in` in `host.rs`), and new queues are asked for; until they are made every such wait ends at once, so that the frame gets to its present, where the renewal is. The card has then not done what the fence stood for. Twelve seconds is far above any work it is given and below the watchdog's twenty.

**What was seen** (2026-12-08, upstream 06c7b857, host ray tracing with every family traced, `LARP_RT_MISS=0`, which is what brings the faults soonest). One start took a burst of page faults as the world came, another a minute and a half later, and then 765 submissions answered `SubmissionsIgnored`; the layer said `host queues: made again ... why="the graphics queue ran none of its last 3 marks" ... marks_lost=3 ... ms=12`, made the swap chain again, and the title went on at the frame rate of before (18 to 19 fps with everything traced) with whole pictures in the frames saved after it. A minute and a half later the same again (`sets=3`, 17 ms), and again the title went on. The run was stopped by hand ten minutes into the world, at 18 fps with a whole picture, after 130 page faults and those two ignored queues; each such run before ended at its first. So the state is the queue's on this Mac too, and a new queue runs work.

New queues asked for by hand in a run without any fault (`queues <tag>` in `LARP_PIPELINES_FILE`) took 25 ms and left the saved frames whole. The tests on the host: each queue runs its beats; a new set runs them; a queue held back while its fence is signalled by hand is found at the fourth look and not before; a wait with no end for a fence nothing signals ends when overdue with the fence at its value.

**What was not seen.** The window itself: this shell takes no picture of the screen (6.1), so that the new swap chain shows the frames is taken from the log (`swap chain: presenting to a window` after each renewal) and from the frame rate; nobody has looked at it across a renewal yet. A wait that does not end has not come up since the code for it was written: that path is tested on a fence of the test's own, not on a card that stopped. And what a renewal costs the picture beyond its three frames (a texture or buffer whose only copy went to the ignored queue) was not looked for; the frames saved after the two renewals show nothing of it.

A probe for the state did not get there (`tools/macos/probes/order`, `stopped`): 64 draws in a row whose every pixel runs for a second were each ended about 91 ms in and reported as `InnocentVictim`, never as the cause, and the queue ran its mark after every one of them. So an ended draw alone does not make this Mac ignore a queue (VIctory-macOS: after the second, on an M5 Pro with macOS 27.0.1); the page faults do.

`LARP_QUEUES_RENEW=0` leaves the queues alone and sends no pulse; `1` asks for both on any host.

**Where it was not enough (2026-12-08, three runs of one evening).** After a hang a fence did not come; the wait was ended from the waiting thread after its 12 s (`card waits: a fence did not come; signalled from the waiting thread`), and the submitting thread then stayed where it was, preparing a submission of 32 to 37 lists, until 20 s without a frame had passed and the title's watchdog ended the title (`stall: no frame begun for 20 s ... preparing a submission ... for 19902.2 ms`, then the title's own write to address 0). In two of the three the queues had been made again once already, a minute or two before. So the overdue wait as it stands leaves too little of the watchdog's time for what comes after it, and what the submitting thread waits in then is not known (no wait of the layer's was noted). Not fixed. Those runs were on a Mac whose GPU driver was in a bad way that evening (7.6).

### 4.22 MetalFX in DLSS's place, generated frames, and the display's own pixels

The title's own upscaler renders two thirds of the output size, and the layer's settings menu offers others in its place (DLSS, FSR, DittoSR) with frame generation on top. On a Mac none of them was there (`DLSS not there: no NGX core (_nvngx.dll, nvngx.dll)`), so the menu's rows for them did nothing, and a larger output meant more pixels drawn.

**The NGX core is Apple's.** D3DMetal ships a library that answers NVIDIA's NGX calls with MetalFX: DLSS with the temporal scaler. A Wine with D3DMetal copied over its `lib` (section 1) has it as `nvngx-on-metalfx.dll`, and what its prefixes hold as `nvngx.dll` is Wine's placeholder of a kilobyte for a library it has not got. Loaded under its own name the library leaves again at once (`Loaded ... nvngx-on-metalfx.dll`, `Unloaded` in the same breath, with `WINEDEBUG=+loaddll`); it sets itself up only as `nvngx.dll`, which is also the name the layer looks for. So `larp.sh` offers both halves to Wine under that name from a folder of its own (`WINEDLLPATH`: `wine-dlls` under `LARP_MACOS_HOME`, the Windows half a copy, the Unix half a link to D3DMetal's shared library, as the Wine's own is) and sets `D3DM_ENABLE_METALFX=1` (`tools/macos/env.sh`, `larp_metalfx`). Nothing of the Wine is changed, and `D3DM_ENABLE_METALFX=0` leaves it all out. The layer then says `DLSS: NGX core nvngx.dll, ..., parameter maps with overloads in reverse order`, the title's upscaler context is answered by DLSS's feature (`DLSS: feature made render=1280x720 output=3840x2160`), and the menu's rows "Upscaler" and "Upscaler mode" do what they say.

**Generated frames.** With an upscaler there, the layer's own frame generator (MVFG, any card) is offered, and it runs on this route: one to five pictures between two of the title's.

NGX's frame generation, which D3DMetal answers with MetalFX's frame interpolator, is offered too, once D3DMetal is given its sign. Asked for the feature it said `Unsupported: Frame interpolation not present on this OS`, on a macOS whose MetalFX has the interpolator for this very process (a native check of `MTLFXFrameInterpolatorDescriptor`, under Rosetta: `supportsDevice:` YES). The refusal is D3DMetal's own, and it is by program: when a D3D12 device is made it looks through the program's folder for files of certain names, and a file `nvngx_dlssg.dll` there switches frame interpolation on, a file `nvngx_dlssd.dll` the denoiser (they are the libraries a title ships with DLSS frame generation and ray reconstruction; only the names count). The layer asks NGX for generated frames itself, whatever the title ships, so `larp.sh` puts an empty `nvngx_dlssg.dll` beside `larp.exe` where there is none (`larp_metalfx`). With it `FrameGeneration.Available` is 1, the layer says `frame generation by DLSS available: at most 1 generated to each frame of the title (2x)`, and `DLSS frame generation: feature made picture=3840x2160 ... render=1280x720` follows in the world. (`tools/macos/probes/order`, `ngx`, asks the core the same questions without the title: the capability map by every getter, and each feature made on a list.) The denoiser is not used: the layer has no ray reconstruction to hand it.

**Which generator.** Both were looked at in their own pictures, which no captured frame holds: a file `ours` in the capture folder has the generator's next twelve pictures saved as it shows them, the generated ones and the title's between them (`crate::capture::ours`, `ours-<n>-title.png` and `ours-<n>-generated-<i>.png`). Under the same turn of the camera from the pad file, at 3840x2160 from 1280x720 and 2x:

| | MetalFX's interpolator | MVFG |
|---|---|---|
| A slow turn (two of the title's pictures 4 of 255 apart): the generated picture's detail against theirs | 85% | 87% |
| A fast turn (29 of 255 apart) | 82%, and the picture breaks into blocks along edges, with doubled strips at the screen's sides | 93%, with waves in the clouds and faint doubles on the water |
| The title's frames a second with it, same scene | 18.4 to 18.5 | 19.2 to 19.9 |
| Generated to each frame | 1 | 1 to 5 |

(The detail is the mean step of the green channel between neighbouring pixels; a generated picture lay 0.6 of the way from each neighbour that the two lie from each other, for both.) So MetalFX's interpolator is there for whoever wants it (the menu's "Frame generator", `dlss`), and MVFG is the better one here and stays what the settings name.

**The display's own pixels.** Wine's Mac driver counts a Retina display in points unless its `RetinaMode` is set: the built-in display of a 16-inch MacBook Pro is then 1728x1117, any wider picture is scaled down to that by the layer and doubled again by macOS, and nothing above 1728 pixels across was ever seen, whatever the output size. With `RetinaMode` the display is its 3456x2234 pixels (`swap chain 3840x2160 on a 3456x2234 monitor`), and a window of 1920x1080 is half as large on the screen as before. So `larp.sh` sets the mode by the output's width, on from 2560 pixels and off below (`larp_retina`; `LARP_RETINA=1` or `0` fixes it), and writes it into the prefix only when it changes.

**The output size is the menu's.** `larp.sh` put `LARP_RESOLUTION=1920x1080` into every start, which goes before the menu's row "Resolution". It now does so only where the title's `settings.ini` says `default`; a size chosen in the menu counts at the next start.

Measured on the house's deck, left alone for forty seconds after the world came, at 5,100 to 5,700 draws a frame (2026-12-08, upstream 9b3d8db9, host ray tracing with the three programs of 7.1 missing; the title's frames, and what the generator shows of them):

| Output | Upscaler, render size | Generated | The title's frames | Shown |
|---|---|---|---|---|
| 1920x1080 | the title's own, 1280x720 | none | 21.6 fps | 21.6 |
| 3840x2160 | MetalFX, ultra performance, 1280x720 | none | 21.0 to 21.9 fps | 21 to 22 |
| 3840x2160 | the same | 1 to each (2x) | 20.4 to 20.9 fps | about 41 |
| 3840x2160 | the same | 3 to each (4x) | 19.7 to 20.3 fps, 21.0 to 21.3 in a second run | about 80 to 84 |

So four times the output's pixels cost nothing against the title's own upscaler at the same render size, and a generated picture at that size costs about a fifth of a frame a second. In play, not the same scene: the street outside by night at 3840x2160 with 2x, 16 to 19 fps of the title's at 6,300 to 8,600 draws; the house's inside at 1920x1080, performance (960x544) and 2x, 24 to 28 fps at 2,600 to 4,200 draws.

**The render size, and a face.** At 3840x2160 from 1280x720 a character's face is soft. It is some 70 pixels wide when drawn and three times that when shown, and the scaler has little to go on: eyes without lids, a beard that is one stain, cloth with no weave. Looked at in pictures saved whole (`LARP_CAPTURE_FULL=1`; a saved picture is otherwise every other pixel of every other row, which cannot tell two render sizes above its own apart) of the shot the title starts the game on, the character from the front at a car park at dusk, with nobody at the pad, 5,200 to 5,600 draws a frame, every ray traced, 4x (2026-12-08, upstream 9b3d8db9):

| Upscaler mode, render size | The title's frames | Shown | The face and the body |
|---|---|---|---|
| ultra performance, 1280x720 | 20.7 to 20.9 fps | about 83 | soft, as above; the skin of the arms one smooth tone |
| performance, 1920x1088 | 17.4 fps | about 70 | lids and irises, the brows' hairs, the beard's strands, the cap's weave, the chain's links, the hairs on the arms, the nails |
| quality, 2560x1440 | 14.1 fps | about 56 | a little more of the same: the cap's mesh, single hairs of the beard |

So the first step up costs a sixth of the frames and gives most of what there is to have, and the second costs as much again for less. The user's settings name `performance` since.

**The textures' levels were part of it, on every host.** The title gives its samplers a bias for its upscaler: the render size's part of the output and one level more, as FidelityFX asks (-2.58 at a third, -2 at half, -1.58 at two thirds; the layer says the value in the log, `upscaler: the title's samplers' level bias`, 120 dispatches into a pair of sizes). It did not reach the host. When the bias changes the title makes its samplers again, and for those it marks for the bias it writes the value into the description's secondary LOD bias, word 12 of `CreateSamplerX`'s 27, with nothing in the first bias word (read in the title's code; and at run time 15 of its 32 samplers came with -2.00 there at half size). The layer took the first word alone, so every texture was sampled as the render size samples it: a level or two coarser than the title means, and than an upscaler is meant to be fed. `larp_gpu::sampler` now adds the two. In pictures of one shot with and without (the house's deck by night, 1920x1088, saved whole): the mean step between neighbouring pixels is 3 to 13% larger on still, textured surfaces (a wall's planks, a door frame, its blinds, a wooden rail), and the blinds' slats and the wood's grain are drawn where they were smeared. The title's frames: 14.1 to 14.2 a second with it, 14.3 to 14.4 without (two starts each way in turn, 6,300 draws a frame; a third start without had 12.2 to 13.3). That D3DMetal applies a sampler's bias was tried first: from a sampler heap and from a static sampler, to `Sample` and to `SampleLevel`, as it applies `SampleBias` (`tools/macos/probes/order`, `bias`: a texture whose levels each hold a value of their own, drawn at four texels to a pixel under eight biases, and every level read back is the one asked for). (The title's own row "Texture level bias" changed nothing in the picture at +1 or at -2, nor the bias the title computes.)

What it is not is a mask the scaler goes without: MetalFX's scaler takes a reactive mask, and D3DMetal's NGX core hands it NGX's bias mask (`DLSS.Input.Bias.Current.Color.Mask`) from macOS 26.1 on (its code: `ngx::reactiveMaskMode`), but the title names no reactive mask and no transparency mask in its dispatches, none in 600 of them in the world, so there is none to hand on.

**The title's settings for people.** Its settings for skin, hair and people's textures are among those the console build has no menu for (`settings.ini`, the part "untested"; the menu's page of that name). What the title holds for each on this console is in the log for every one a start sets: the layer names the title's value beside its own as it puts them in (`the title's first settings apply: ours put in: ... (the title's medium)`).

| Setting | The title's | Offered up to |
|---|---|---|
| `subsurface_scatter_quality` (skin) | medium | ultra |
| `fur_display_quality` | medium | ultra |
| `hair_gpu_memory_budget`, `hair_simulation_quality` | high | ultra |
| `people_texture_limit`, `people_props_texture_limit` | ultra | ultra |

With the first four at ultra the title's frames were as many as before (20.5 to 20.9 a second at 1280x720, 17.4 at 1920x1088), in seven starts of a minute in the world with no error of the card's. What they change in the picture could not be told from the character's pose, which is another in every start; they are set because the user asked for the character's detail at its most, not because a gain was seen. (Three more of the title's, one step under their top there, were tried with them and are not kept, having no tie to people that was seen: `tessellation`, `alpha_transmission`, `decal_quality`, with the same frames a second.)

What was not seen: the screen (6.1). The frames saved at 3840x2160 are whole and sharp; how the generated ones are paced there is the user's to say, who had "it's looking great" for the first of these runs. And the Neural Engine refuses a model at every start (`com.apple.appleneuralengine Code=26 ... Bad argument error`, three lines), as MacBox GDK found for a Wine loader with no code signature, which there made the temporal scaler time the card out. Here no run with MetalFX had a timeout; what the missing signature does cost here is in 4.23.

What DLSS has that this does not: NVIDIA's DLSS 5 (announced for the autumn of 2026) is a model that lights and shades the picture anew from its colour and motion vectors; MetalFX has nothing of the kind. Of the rest, upscaling and generated frames are here, and the denoised upscaling of ray-traced light (ray reconstruction there, MetalFX's temporal denoised scaler here, which D3DMetal offers by the same kind of sign) waits for a client in the layer.

### 4.23 A signed loader, and what its absence costs

A Wine built from source has no code signature on its loader (`lib/wine/x86_64-unix/wine`, the program every Wine process is). Two things follow on this Mac, the first seen at every start and the second found by chance:

- The Neural Engine refuses three models when a D3D12 device is made (the lines of 4.22's end).
- **The title's GPU page faults come only with the unsigned loader.** With a signature, none has been seen.

The second was found on 2026-12-08 with a copy of the Wine whose loader was signed ad hoc (`codesign -f -s -`: no certificate), made to see whether MetalFX was any better with the Neural Engine. It was not: the same frame rate (19.4 to 19.7 fps signed, 19.6 to 20.4 unsigned, one scene at 7,500 draws, no generated frames), the same detail in the upscaled picture (within three parts in a hundred) and in MetalFX's generated ones (4.22's table is the signed run; unsigned 85% on the slow turn). But the runs on the copy had no page fault:

| Starts, each left in the world (3840x2160, MetalFX, MVFG 4x, host ray tracing with the three programs of 7.1 missing) | Signed | Unsigned |
|---|---|---|
| Five and five in turn, 120 s each | 0 of 5 with a page fault | 2 of 5 (2 and 6 faults) |
| Every start of that afternoon, 30 to 600 s each | 0 of 18 | 6 of 12 |
| Every family of rays traced (`LARP_RT_MISS=0`): ten minutes, and five more runs of two and a half to five (thirty minutes in all) | no page fault, no hang, nothing ignored | 130 page faults and two ignored queues in ten minutes (4.21's run, that morning, at 1920x1080) |

The two Wines are the same files but for the signature (the copy is a clone), in other folders. Why a signature should matter to what a compute program reads on the card is not known; that the Neural Engine's refusal and the faults go together is all that was seen, and a chance of six faulting starts in twelve all falling on one side is under one in a hundred.

`tools/macos/own-wine.sh` makes that copy: a clone of the Wine the scripts find, in `LARP_MACOS_HOME/wine-cx`, which is where they look before they take a borrowed one, with its loader signed ad hoc. On APFS the clone shares its blocks with the original and takes no space; the original is not changed. `--check` says which Wine the scripts run and whether its loader is signed, `--remove` takes the copy away.

What this leaves of 7.1 and 7.2 is to be measured again on a signed loader: whether the world's start still fails, and whether the three programs of 7.1 bring a fault beyond those thirty minutes.

**Every ray is traced again where the loader is signed.** The three programs were made to miss for the faults they brought, and without their rays the screen's shadows show in blocks where a large shadow falls: the tiles the title marks as wholly shadowed stay dark and the rest, whose rays all miss, is lit. So where host ray tracing is on, `LARP_RT_MISS` is not given and the loader has a signature, `larp.sh` gives `LARP_RT_MISS=0` and names it in `LARP_SET_BY_LAUNCHER`. The choice is then the launcher's and not the user's: the menu's rows for the families are not fixed by it, and what they keep goes before it at the start (`apps/larp`, `named_by_launcher`). On a loader with no signature nothing changes, the three miss.

What it costs, at the start's own shot of a car park at dusk (5,300 to 5,500 draws a frame, 3840x2160 from 1280x720, the title's frames over the 25 s before anybody takes the pad, two starts each way in turn): 19.5 a second with every ray traced, 19.7 and 20.1 with the three missing. No error of the card's in the four, nor in four minutes of play on the new default. (The other traced start is left out: its window was behind the terminal's and it waited a second for a drawable twice, 6.1.) That scene has no large shadow, so it says what the three programs cost where they have little to do, not where a shadow fills the picture. By night in the same shot, with the families of rays switched through the live file for 25 s each (4.20; 1920x1088 by then): 7.9 to 8.7 a second with every ray traced, 8.5 with the three missing, and 9.4 with every family missing, while the scene's own load went between 3,700 and 7,300 draws a frame. So the three cost nothing there that could be told from the scene's swings, and what makes the night slow is not the rays (6.2).

## 5. Switches

| Variable | Default | |
|---|---|---|
| `LARP_PATCH_MASKED` | on under Rosetta | `0` leaves the stores of 4.2 alone; `1` replaces them on any host |
| `LARP_PATCH_ZERO_LOOPS` | on under Rosetta | `0` leaves the zeroing loops of 4.3 to the exception; `1` replaces them on any host |
| `LARP_IDLE_THREADS` | unset | `1` passes a title thread's idle priority on (4.4) |
| `LARP_UNKNOWN_BUILD` | unset | `1` runs a title the layer has no tables for; only for the stand-in title of `smoke.sh` |
| `LARP_RESOLUTION` | the settings menu's row, else `1920x1080`, in `larp.sh` | the title's output size; `title` for its own (4.22) |
| `LARP_RETINA` | by the output's width in `larp.sh` | `1`: Wine's Mac driver shows a Retina display in its own pixels, `0`: in points; unset, in pixels from an output 2,560 wide (4.22) |
| `D3DM_ENABLE_METALFX` | `1` in `larp.sh` where the Wine has Apple's NGX core | Apple's switch for DLSS answered by MetalFX; `0`: `larp.sh` does not offer the core to Wine, and the layer finds no DLSS (4.22) |
| `LARP_METAL_COMPILE` | `max` in `larp.sh` | `off` leaves Metal's compile concurrency alone, `observe` only reports it (4.8) |
| `D3DM_SUPPORT_DXR` | `0` in `larp.sh`, or the menu's row | Apple's switch for host ray tracing: `1` turns it on (the title's lighting as it should be, and on a loader with no signature the faults of 7.1: there the three programs that bring most of them miss unless `LARP_RT_MISS=0` says to trace them too). Unset, `larp.sh` takes the settings menu's row "Host ray tracing" (4.20) |
| `LARP_RT_MISS` | by host | which of the title's rays miss in the layer's own programs: unset, the reflections' without host ray tracing and `faulting` (the three programs of 7.1) with it (4.19, 4.20); with it and a signed loader `larp.sh` gives `0`, none (4.23) |
| `LARP_RT_LIVE` | on with host ray tracing | `0`: the trace programs are made in one form, and no family of rays is switched while the title runs (4.20) |
| `LARP_NAME_THREADS` | unset | `1` names a thread after the compute pipeline it asks the host for, which `tools/macos/metal-trail.m` reads (7.1) |
| `LARP_ALLOW_NO_RT` | `1` in `larp.sh` and `test-wine.sh` without host ray tracing | the layer stops on a host device that reports no ray tracing (exit code 78, since upstream's #1830); `1` has it run anyway, which is the Mac's route: the ambient light (4.17) and the reflections' misses (4.19) stand in for what is dropped |
| `LARP_LISTS_TOGETHER` | unset | `1` sends a submission's lists in one call (4.11) |
| `LARP_RT_SHARED` | unset | `1` builds ray-tracing structures in the title's blocks (4.12) |
| `LARP_HEAPS` | unset | `process` keeps the layer's memory in the process heap, `mimalloc` in the allocator every other host has (4.13) |
| `LARP_FENCE_EVENTS` | unset | `trust` waits for a fence's event alone, without reading the fence again (4.14) |
| `LARP_QUEUES_RENEW` | on under Wine on macOS | `0`: the host queues get no mark at a present and are not made again when the system stops listening to one (4.21) |
| `LARP_INSERT_LIBRARIES` | unset | libraries of one's own for the title's process (a tracer); `larp.sh` puts them into `DYLD_INSERT_LIBRARIES`, which macOS hands on through no shell |
| `LARP_SHADER_SAVE_FAILED` | unset | a folder for the title's shader containers that do not translate |
| `LARP_PADS` | `auto` in `larp.sh` | `hid` has SDL take game pads from IOHID (`SDL_JOYSTICK_MFI=0`), `mfi` leaves them to the GameController framework; unset, `larp.sh` looks and chooses (4.10) |
| `LARP_PAD_WAKE` | `1` in `larp.sh` | `0`: `larp.sh` does not begin the Xbox protocol with USB pads that speak only it, neither before the start nor with one plugged in while the title runs (4.10) |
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

A run is measured with the title's window in front and nothing over it. macOS holds back the drawables of a covered window's layer: a present then waits for one for up to a second (`-[CAMetalLayer nextDrawable]`, 1,002 ms at a time), the frame times get one such second in every other five-second line, and the frame rate falls and wanders (12 to 17 fps where the same scene had 19). An afternoon's measurements went that way while a browser played video in front of the title; `tools/macos/metal-drawables.m` (loaded with `LARP_INSERT_LIBRARIES`, `LARP_METAL_DRAWABLES=observe`) says how long each drawable was waited for and what the layer is (here: display sync off, three drawables), and has words to change both for a try (`nosync`, `sync`, `count=2`, `apart=<ms>`); none of them is a cure for a covered window.

From a start to the world: about a minute with warm caches (the listed pipelines 23 to 32 s, then the load). When every shader must be translated and compiled again (a change of the translator, which every pull of upstream can bring; another `D3DM_` switch): about nine minutes before v1.2.0, and about six with v1.2.0 and the heaps of 4.13 (353 s for the listed pipelines; a part of the slowest translations was already there from a run that was stopped, so a first start from nothing takes longer).

Without those heaps the same first start made two or three pipelines a second for as long as it was watched (14 minutes, 1,350 of 70,000). Two things came together. v1.2.0's translator takes three to four times as long over the title's `CS_RaytracingResolve` programs, of which the shader archive has one for every material (more than 435; one alone 0.9 s before, 3.3 s since; 244 of them on 12 threads 37.8 s before, 123.0 s since): five rounds of its widen retry at about 400 ms each, one or two more branches taken wave-wide a round. And Wine's heap lock (4.13) lets twelve workers do the work of four. `LARP_TRANSLATE_SLOW=<ms>` and `LARP_TRANSLATE_ONLY=<text>` with `larp translate <archive>` name such programs and time one alone. A pixel program or two take far longer still and not the same from run to run (`PS_DeferredTextured_AlphaClipNC` alone: 1.5 s to 55 s of one thread, before v1.2.0 and since; not looked into).

### 6.2 Frame rates

| Scene | Setting | Frame rate (median) | GPU |
|---|---|---|---|
| Opening scene | 1920x1080 | 23.6 to 24.0 fps | 96% |
| Opening scene | 1280x720 | 29.2 fps | 95% |
| Opening scene | 1920x1080, `--console series-s` | 29.4 fps | 93% |
| Opening scene | no host ray tracing (`D3DM_SUPPORT_DXR=0`) | 30.5 fps, **nearly black picture** | 93% |
| First playable scene, standing still | 1920x1080 | 19.3 to 21.2 fps, about 5,000 draws a frame | 98 to 100% |
| First playable scene | 1920x1080, structures in buffers of their own (4.12) | 24.6 to 24.9 fps (one run of 170 s) | |
| First playable scene | 1920x1080, no host ray tracing, `LARP_AMBIENT=0` | 27 to 29 fps, **dark interiors** | |
| First playable scene | 1920x1080, no host ray tracing, the ambient light of 4.17 (`larp.sh`'s default) | 27.8 to 28.2 fps facing the window, 22 fps facing the room (6,700 draws a frame) | |
| The house and the deck outside it | 1920x1080, no host ray tracing, upstream 21c1c03 | 24 fps at 8,600 draws a frame, no GPU error in 11 minutes | 97% |
| The house and the deck outside it | 3840x2160 (`LARP_RESOLUTION=4k`), no host ray tracing | 16 to 19 fps (median 18) at 2,500 to 8,200 draws a frame; ten page faults in three minutes, each with a frame line of 2 to 7 fps | 100% |

(Opening scene with `LARP_FRAME_RATE=60`, the frame lines from 8 s to about 70 s after the world's first; the playable scene with the title's cap of 30.) The GPU is the limit at 1920x1080: no thread of the process is busy more than 40% of the time, and the layer spends 4 to 5 ms of a frame preparing submissions. Going from 1920x1080 to 1280x720 takes 8 ms off a 42 ms frame, so about two thirds of the GPU's frame does not depend on the picture's size. Where the GPU has room (the opening scene at 1280x720 without ray tracing, 34.7 fps at 84%) the title's own frame under Rosetta is what is left, about 29 ms.

The frame rates of the playable scene at other sizes are not in the table: those runs, with host ray tracing, ended in the GPU errors of 7.1 before they could be measured.

**By night** (2026-12-08, upstream 9b3d8db9; the shot the title starts the game on, a car park before a row of shops, left alone; 3840x2160, generated frames 4x, every ray traced, a signed loader). The title's frames fall from 17 a second at dusk (1920x1088; 20 to 21 at 1280x720) to between 8 and 11 once night has fallen, two and a half to three minutes in, at either render size, and the card is then 77 to 86% busy where it was full at dusk. It is not the rays: with every family of rays missing the shot had 9.4 a second, with every one traced 7.9 to 10.6 (4.23). Nor is it the card's work as the profile of 6.3 counts it: half a minute of it at dusk and half a minute by night, in one run, gave 42 and 47 ms of compute a frame, 3.9 and 5.9 ms of buffer copies and the render passes as before (the programs that resolve the traced light 5.9 and 8.2 ms, in 70 and 97 pipelines): a tenth more work where the frame takes twice as long. Under the profile the draws went from 6,300 to 12,500 a frame, in 250 to 270 commits. So by night the frame waits for something that is not the card: the title's threads under Rosetta, or the layer's work on them, with more lights and more of their passes to record. Which of the two was not found.

### 6.3 Where the GPU's time goes

A Metal System Trace attached to the running title (`xcrun xctrace record --template 'Metal System Trace' --attach <pid> --time-limit 6s`, then `xctrace export`) gives the card's busy time by channel: **compute 614 ms a second, fragment 117, vertex 57**. The title's frame is compute work first: about 2,400 dispatches a frame through about 770 pipelines, most of them a few 32- or 64-thread groups, and about 500 barrier calls with global barriers between them, each an ordering the card must keep. By what the programs are (their names in the title's shader archive): 630 indirect dispatches a frame of 242 per-material `CS_RaytracingResolve` programs, then imposters, particles, strands, skinning, culling and a small neural network's operators, and some thirty screen-sized passes.

Two tools say more than the channel:

- `LARP_METAL_PROFILE=<file>` (`tools/macos/metal-profile.m`, loaded by `larp.sh`): the card's time by kind of work, from Metal 4 timestamps around every compute encoder, every change of kind inside one, and every render encoder's vertex and fragment stages. It puts a barrier at each of those places so that the timestamps mean what they seem to (the file's head says what was measured about them), which makes the run slower (14 fps where a plain run has 24): its sums compare kinds of work, they do not add up to a plain frame. In the opening scene: compute dispatches 32 ms of the 49 ms a frame it accounts for, fragment stages 7.5, copies 3.5 (3,800 of them), vertex stages 3.3, acceleration structures 2.6. Of the compute time, the `CS_RaytracingResolve` programs are about a quarter and no other role is over 3%: it is the number of small dispatches, not one costly program.
- `LARP_DISPATCH_STATS=<file>`: the layer's count of dispatches by host pipeline (threads per group, direct, indirect, groups). Metal's pipelines have no names; one of the profile's is found in this file by those numbers, and its program's name by the hash.

**The house's deck, with host ray tracing (2026-12-08, upstream 06c7b857).** The same profile where the title is played now (the menu's host ray tracing on, the three programs of 7.1 missing; 21.6 fps plain, 11.6 under the profile), with `LARP_NAME_THREADS=1`, which has the profile name each pipeline after the title's program (the thread that asks D3DMetal for it): 47 ms of work a frame, which is the plain frame's length, so the card overlaps little there either. Compute 28.1 ms, fragment stages 7.8, vertex stages 5.4, copies 4.1 (buffer to buffer 2.5, buffer to texture 1.4), structure builds 1.4. The compute time is flat: 569 pipelines have a share, the per-material `CS_RaytracingResolve` programs 6.0 ms between them (82 pipelines; of their thousand indirect dispatches a frame 72 ask for a group), and no other family as much as a millisecond (`CS_TAA2_Resolve` 0.70, the two classified gathers 0.62, the strands 0.56, the peds' skinning 0.50, the reflections' trace 0.51). The frame's 3,000 dispatches are not where it goes: the 413 one-group dispatches of `CS_ComputeImposterTransform` take 0.2 ms together, and leaving them out of a running title (`LARP_PIPELINES_FILE`, `skip`) changed nothing. So there is no program to make faster and no count to cut: what is left is what every translated program costs, or fewer pixels.

One thing every program shares was tried on that scene and is not kept: a 16-bit float result is rounded to nearest even on its bits, and the branch for denormal halves can be one f32 add of 0.5 in place of some twenty integer operations (BareMetalVI's `narrow16`: 15 to 20 ms a frame there, on its own Metal host; exact for every f32, which a test over the range showed here too). Two runs of the deck, a minute each: 21.6 fps before, 21.9 with it, which is the noise between runs. The programs that project measured it on (half-precision multiply-adds of a compute graph, 31% of its GPU time) do not run in this scene.

`LARP_PIPELINE_STATES=<file>` (or `stderr`) writes a line for every graphics pipeline before the host is asked for it, with the pixel shader's hash as D3DMetal prints it: with one worker (`LARP_PRELOAD=1 LARP_PRELOAD_THREADS=1`), what the host says after a line is about that pipeline. `larp translate <archive> --pipelines` takes `LARP_TRANSLATE_STAGES=ms`, `LARP_TRANSLATE_TRACE=1` and `LARP_TRANSLATE_PS=reads` for the same question without the title.

## 7. Open problems

### 7.1 Host ray tracing faults the GPU

With host ray tracing on (`D3DM_SUPPORT_DXR=1`), D3DMetal's log shows command buffers that end with `kIOGPUCommandBufferCallbackErrorPageFault` or `kIOGPUCommandBufferCallbackErrorHang`; the buffers in flight with one are discarded as `InnocentVictim`. After a few, macOS answers every later commit to that queue with `SubmissionsIgnored`: the title goes on at its full frame rate with a black picture and an idle GPU, or the layer waits for a fence that never comes (`stall: no frame begun for 20 s`, then the title's own watchdog). (Since 2026-12-08 the layer makes new queues in both cases, 4.21. And everything below was measured on a Wine whose loader has no code signature: with a signed one the same runs had no fault, 4.23, so what follows is what the faults are where they still come.) Every run of the playable scene with host ray tracing met one within three minutes, most within one. So did one on 2026-12-07 with upstream 21c1c03, in the house: 26 to 27 fps with the title's own light, two page faults and six hangs in the world's first two and a half minutes, then no frame for 20 s with the relay thread waiting for the card, and the title's watchdog ended it (its crash report's upload goes nowhere: the layer lets a title reach loopback only, `larp-hle`'s `net.rs`).

What the system says they are (`/Library/Logs/DiagnosticReports/gpuEvent-wine-*.ips`, one per GPU restart until the day's limit of reports; the kernel log has `IOGPUScheduler::hardware_error_interrupt` for each): of 24 for the title, 16 were `BIF0 page fault`, a read by a compute program at an address nothing of the process lies at (0x12000, 0x100000, 0x23be6d34840, 0x6dbeec00000, ...; 15 of them from one requestor), 4 `MMU interrupt`, and 4 `CDM Kill timeout`: the card could not stop a compute program within about 100 ms (the commits with a hang end 100 to 130 ms after they begin, whatever they hold). The "hang" is not a program that runs long: the work that had not finished when the card gave up was the meshlet culling's indirect dispatches in one commit, the layer's own argument clamp (one group of 64 threads) in another, nothing at all in a third.

Without host ray tracing (`D3DM_SUPPORT_DXR=0`) no run failed once it was in the playable scene: three of 200 to 560 s had no GPU error there. That is why `larp.sh` leaves it off. (The world's start fails without it too: 7.2.)

What was found on the way, and fixed: the lists of one call are not run in order (4.11), and the structures lay over each other (4.12). Neither ended the faults. What was ruled out, each by a run or a test:

- The indirect dispatches' records: read back at the fault, each held what its writer put there (0 to 2,523 groups). (`tools/macos/metal-trail.m` prints the work of a commit that ends so, in order, with when each part was done and each indirect record's three words; like the other two it is loaded with `LARP_INSERT_LIBRARIES`.)
- The order of passes: with every Metal pass made to wait for every stage of all passes before it (a consumer barrier at each encoder's start and every stage in D3DMetal's own queue barriers: `tools/macos/metal-serial.m`), and with the title's compute queues on the graphics queue (`LARP_ONE_QUEUE=1`), the hangs came as before.
- The order of a call's builds (a barrier behind every build), and instances that name no bottom level (given a bottom level of one triangle in place of address 0).
- Reads and stores through null views, past a view's end and through root views at address 0 or past their buffer: D3DMetal gives zeros and drops the stores (4.11).
- `D3DM_BOUNDS_CHECK=1`.

- What a ray query meets (`tools/macos/probes/order`, `rays`: a bottom level of 1,024 triangles, a top level of one instance, 13 to 85 million rays a case). In the view slot: an empty top level, a null structure view, a raw view of a zeroed buffer or of garbage, a top level released since. In the instance: mask 0, no bottom level, a bottom level's address that is nothing's, inside the bottom level, a plain buffer's, a released one's; a transform of NaN, zero, infinity or 3e38. In the triangles: a third of them NaN, infinite, 3e38 or noise. The bottom level released, or built again where it lies, under a top level that still names it; both levels built again by every list ahead of its rays, with and without UAV barriers. The instance description written by a compute pass of the same list ahead of the build, as the layer's own pass writes them, with and without the transition between. Rays with a NaN or infinite origin, a zero or NaN direction, TMin over TMax, NaN extents, and all of these in one wave with plain rays. No case faulted or left a ray unanswered: D3DMetal answers a miss wherever the structure, the instance or the ray is not a valid one. (Two differences from Windows drivers that can cost picture: with 3e38 or noise in a third of a bottom level's triangles no ray hits its valid ones either, and a bottom level released under a top level takes its instance with it.)
- Updates and compactions: with every update made a full build and every compaction a clone, a run had two page faults and two hangs before it reached the playable scene.
- The buffers' lifetime: with no structure's buffer, block or shown top level ever let go, a run was ignored by the card within seconds of the world's first frame.
- Group waits that part of a thread group never reaches (a quarter of the group returned before them, or branching around them): every dispatch finishes, at the rate of the plain form (`order.exe kill`, barriers 2 and 3).
- Buffer views by element that end past a buffer's first 4 GiB (D3DMetal has no views by byte offset; the AMD fork `larp-amd` makes such views null): none was made in a session.

**With v1.2.0** the shadow-ray replacements trace a light record's heap slot only when it shows a structure (upstream d6fd4bf, found on AMD RDNA 2, where a slot holding a texture or buffer was walked as a structure: the same picture as here, a read at an address that is nothing's or a walk that never ends), and a descriptor joined after a per-lane skip is the wave's (0d2f75b). They did not end the faults here, and by the probe above D3DMetal does not walk such a slot anyway. Three runs since: one as it is played five minutes in the playable scene at 20 to 25 fps with eight faults (none in its first minute) before the card stopped answering (`stall: no frame begun for 20 s`); the two with the changes above had four faults within a minute of the world's first frame.

The AMD fork's other fixes for a lost device are for that driver's compiler (a heap index read once for the wave before its handle is made; some programs' heap indices marked non-uniform; pixel programs' discards made one exit) or are upstream's since (the view heap's size and the replacement shaders built for both; unfilled indirect records run empty). Its fences around the title's own BVH builder's atomics (`LARP_BVH_FENCES`) were not tried here.

#### Which programs: a split by the miss-only variants (2026-12-07, upstream bcbd0f1)

Every replacement that traces has a miss-only variant (4.19), and `LARP_RT_MISS` takes a list of hashes. So with host ray tracing on, any set of the 64 can be the only ones whose queries are real while the rest miss. All runs below are in the house and on its deck, the errors of play counted apart from those of the world's first half minute (7.2), which come with and without ray tracing:

| real queries | the card's errors in play |
|---|---|
| none: the structures built, every query a miss | none in 180 s |
| the reflections' six (`RaytraceVBuffer_*`) | none in 150 s |
| the screen probes' eight | none in 150 s |
| the gathers' eight | none in 150 s |
| the six others (collisions, `PPR_Raytrace`, ...) | none in 150 s |
| the shadows' 36 | two page faults and two hangs in 95 s, then ignored |
| of those, the local lights' seven (`TraceShadowRays_*`) | none in 150 s |
| the sun's twenty (`RTShadowTrace32*`) | one page fault, 172 s in |
| the distant shadows' four | none in 150 s |
| the irradiance cache's two (`IrradianceCache_ShadowTrace*`) | none in 180 s |
| `RaytraceShadows_Mixed` and `_Shared` (`0873f80dd84a3c5c`, `51ada146938b49a2`) | page faults in both runs, the first 31 and 74 s in |
| those two, the cache's two and `LaserLightShadowRaytracing` (`32ed072b9f845048`) | a hang 47 s in, then no frame |
| all but `RaytraceShadows_*` | three hangs, 157 to 298 s in (a second run stood still 41 s in with no error of the card's) |
| all but `RaytraceShadows_*` and `LaserLightShadowRaytracing` | no hang; three page faults 219 s in, then ignored (23.5 fps over the run) |
| all but those three and the sun's twenty | nothing for 320 s, then a hang and no frame after it |

So most hangs of play come with `LaserLightShadowRaytracing`, one group of 32 closest-hit rays a frame: it had real queries in each of the four runs that hung within five minutes, and in none of the seventeen that did not; the one hang without it came 320 s into the last run of the table. The page faults of play come with `RaytraceShadows_*`, the title's shadow rays for the screen, within a minute or two, and more rarely with something else: both runs that faulted in play without it had the sun's shadow rays real. Building the structures faults nothing. (Page faults in play are not the trace programs' alone: without host ray tracing, one of that day's three runs had three of them, 71 to 138 s into the world at 12,300 to 12,600 draws a frame, and went on drawing.)

With those three programs' rays missing, a run has the title's own light at 23.5 fps (the deck in a low sun with the palms' shadows on its boards and the room in the glass door) for three to five minutes, which is not yet a way to play: `D3DM_SUPPORT_DXR=1 LARP_RT_MISS=0873f80dd84a3c5c,51ada146938b49a2,32ed072b9f845048` (since 4.20 what `D3DM_SUPPORT_DXR=1` alone gives on a loader with no signature, and `LARP_RT_MISS=faulting` by name). The world's start is as it was (7.2): of this day's 33 starts with host ray tracing that reached the world, 13 had an error of the card's in its first half minute.

**The page faults are not the rays'.** `RaytraceShadows_Mixed` alone, changed step by step (`shaders/replace/0873f80dd84a3c5c.compute.hlsl`, the changes not kept): with its first query's instance mask 0, a page fault 143 s in; with all three masks 0, so that no ray enters an instance, 194 s in; with no query at all and the code behind each query fed from the ray's values, so that what computes them stays (a hit where they hold no number), four page faults 101 s in and, in a second run, one 300 s in; the program as it is with every submission waited for (`LARP_GPU_TIMING=1`), 400 s in. Its miss-only variant never faulted: there nothing is stored on a miss, and the compiler drops every load with the stores. So it is one of the program's own loads, which run only when its rays are real: of its ray list (a typed buffer at an index made of the group's number), of two textures at the pixel a list entry names, of constants through the heap view. Which one is not found: a run tells in two to seven minutes, and not every time.

What D3DMetal does with such loads one at a time (`tools/macos/probes/order`): a root view read up to 4 GiB past its buffer's end, a typed view (`Buffer<float4>`, `RWBuffer<float4>`) read and stored up to element 2^27 of 256, a texture loaded at (2^31 - 1, 2^31 - 1), at (-1, -1) and at levels it does not have: every program ran to its end, no error. So an index out of range alone is not it; what is left is a view that is not what the program takes it for when it runs.

**The hang's program does nothing unusual either**, by the same probe (`rays`, now with the ray flags the title's programs use, geometry whose every triangle is a candidate, and a candidate loop with no end of its own, as the title's are): with `FORCE_OPAQUE`, with and without `ACCEPT_FIRST_HIT_AND_END_SEARCH` and the cull flags, no query has a candidate; with no flag the loop makes as many passes as the ray crosses triangles (1,024) and stops; a commit and `Abort` end it. Rays that hold no number, are infinite, zero, or the wrong way round, corners that are, transforms that are, a bottom level updated in place by every list over corners that are (with the top level built again behind it, and not), and a view slot with an empty top level, a null one, a plain buffer, garbage or a top level released since: never a pass more, never an unanswered ray. Asking the shadow rays for the closest hit instead of the first (four programs, the flag taken out) left one hang in 180 s.

**How the program of a failed commit is found.** `tools/macos/metal-trail.m` (loaded with `LARP_INSERT_LIBRARIES`) with `LARP_METAL_TRAIL=each` puts a barrier and a timestamp behind every dispatch and says of a commit the card ends which piece of work was the first not done; `LARP_NAME_THREADS=1` has the layer name the thread that asks the host for a pipeline after the title's program, and the tool names Metal's pipeline by it. (It costs two thirds of the frame rate.) Two ways that did not work: Metal's shader validation compiled into every compute pipeline ends Metal's compiler service on the title's large programs (`llvm::report_bad_alloc_error` under `ScalarEvolution`, after minutes each), and with the validation merely switched on for the process (`MTL_SHADER_VALIDATION=1`, default state none, a handful of small programs chosen) the title's first screen took sixteen minutes over its pipelines and then drew a frame every thirty seconds. And the kernel's log is no sign: `IOGPUCommandDescriptor::prepare ... preparedBytes != requiredBytes` comes 100 to 850 times a minute in every run, with errors and without.

Not looked at yet: which load of `RaytraceShadows_*` it is; what `LaserLightShadowRaytracing`'s 32 rays meet that the other programs' rays do not (its lights' records, its mask 0xD5, a closest hit over the whole top level); the 9,000 buffers of 4.12 against one heap of D3DMetal's choosing.

### 7.2 The world's start

Of eight runs without host ray tracing, three failed between the world's first frame and the playable scene: one stood still at the first frames (the layer waits 20 s for the card, `stall: no frame begun for 20 s` with the relay thread in `CardWait`, no GPU error in D3DMetal's log, then the title's watchdog); one had two hangs 14 s into the opening scene, at a frame of 12,422 draws that took a second, and was ignored from then on; one took two page faults while the world loaded and went on.

Not found. One reading of the hangs that fits what 7.1 measured (they end about 100 ms into their commit whatever it holds, the system calls them kill timeouts, and they come where the card is busiest: with ray tracing, and in the frames that load the world) was that the card is asked to stop a compute pass for other work and the pass is too long to stop in time. A probe does not bear it out (`order.exe kill`): dispatches of 64 to 262,144 threads that run 100 to 850 ms each, alone and beside two other queues of the process sending compute work as fast as it runs, with and without group waits, 200 short dispatches to a list: every one finished. What it leaves open is pressure from render passes and from the window server.

**Since the fixes of 4.14 to 4.16** (2026-12-07, upstream e6a5d54, no host ray tracing): of nine world starts, three ended with the queue ignored within seconds of the world's first frames (two after four page faults, one after four hangs), six went on clean (one for 400 s at 27 to 28 fps); none stood still. That is the rate of before, so those three fixes are not what the page faults and hangs of the first frames come from. Two more things were ruled out with the same start, each failing as before:

- Work in flight while the layer goes on: with every submission waited for (`LARP_GPU_TIMING=1`, which also means no view slot changes and nothing is let go while a list runs), two of five starts took their four page faults.
- The order of dispatches inside a compute pass: with a barrier behind every dispatch of every compute encoder, on top of every pass waiting for all before it (`LARP_METAL_SERIAL=each`, 688,448 such barriers in a run), the first start took its four page faults.

**Where the card was (2026-12-07, upstream bcbd0f1; `tools/macos/metal-trail.m` with `each`, 7.1).** The page-faulted commits of the start, two caught, are the meshlet culling's and little else: `CS_BatchCullInitArgs` (16 groups), then for each batch the indirect dispatches of `CS_BatchCullMeshlets`, `CS_BatchCullPreSkinnedMeshlets` and `CS_BatchCullInitArgs`, 13 to 50 records in all, ended by the fault within a millisecond; in the one with timestamps the first dispatch not done was `CS_BatchCullPreSkinnedMeshlets` (its record lies where the CPU cannot read, so it may have asked for no group). The hung commits of the start, three caught, all with host ray tracing, last 133 to 147 ms and stop at the same place: behind the reflections' trace (`RaytraceVBuffer_*`, done) and `CS_DeferredFallbacksWater_SkyProbe` (done), `CS_GenerateShaderBinOffsets` (257 groups of 64) is the first dispatch not done, and `CS_ClearShaderBinCoordCounts` and `CS_GenerateShaderBins_Tiled` behind it are not either. Neither program has been read yet.

What is left is what a single program reads. Metal's shader validation does not get to name it: kept to the compute pipelines, or to a few of them, it was tried and is of no use here (7.1).

**With the queues made again (4.21)** (2026-12-08, upstream 06c7b857, host ray tracing with the three programs of 7.1 missing, which is how the menu had it): six starts one after the other, each left for 150 s in the world. All six were still running then, at 17 to 20 fps on the house's deck by night. Four had page faults (14, 4, 12 and 8); in one the graphics queue was ignored two minutes in (765 submissions), the queues were made again and the run went on at the frame rate of before; none stood still, so the wait that is ended after twelve seconds was not needed in any. The faults themselves are as before: this is what they no longer cost.

**A restart of the Mac does not help** (2026-12-08, upstream ec5e99e, host ray tracing with the three programs of 7.1 missing): the two starts made right after one, with nothing else having used the card. The first took a page fault as the world loaded and stood still (`stall: no frame begun for 20 s`, the relay thread in `CardWait`), and the title's watchdog ended it. The second reached the world, took eight page faults in its first two minutes there and five more two and a half minutes later, and was ignored from then on. So what is left on the card by earlier runs is not what the faults come from.

### 7.3 Mesh programs over Metal's output limit in any order

143 mesh programs are over Metal's 32,768 bytes even in their smallest order (4.6), at 260 to 292 bytes a vertex against the 256 that fit: 282 of a run's pipelines are still refused, and their draws dropped. They are variants of the character, mirror-reflection and lit-transform families (`PedTransform*Fire`, `*_Decals`, `MirrorReflectionPedTransform*`, `TransformLit`), not the common ones. What each needs, counted over the 173 such pairs of mesh and pixel program in a run's pipelines:

- **119 fit once the outputs the pixel shader never reads are left out.** Done (2026-12-07): on a host that counts as Metal, a pair still over the limit is translated anew, the mesh program without the arbitrary outputs its pixel program reads no component of, and the pixel program without those inputs (`emit::link_mesh_read`, `pipeline/mesh_prune.rs` `link_read`; the idea is VIctory-macOS's `translate_linked`, the code is upstream's pull request #1597 taken one step further). What is left is put in its smallest order again. In the first start with it over a hundred pairs were linked (33,792 or 34,816 bytes down to 30,720 or 31,744), D3DMetal took every one of their pipelines, and over fifty pairs were still over the limit and refused: the two kinds below.
- **43 more fit when the unread channels at an element's ends are trimmed too**, which both stages must then declare alike.
- **11 need more** (`TransformLit` with `TexturedDeferred`): they fit without their clip distances, which cost 20 bytes a vertex. VIctory-macOS leaves out the distances such a program writes as constants that never clip.

### 7.4 Pixel shaders that read a triangle's corner values

164 pixel shaders use `attributeAtVertex`, which Metal's converter does not take (`Failed to compile fragment function`, no more is said): 330 pipelines, among them the cascaded shadow passes and the trail maps. Every one of the 164 fails in every pipeline, and no pixel shader without the operation fails so.

### 7.5 Smaller

- A list's compute dispatches may overlap on this host wherever the title names no barrier (4.18): one pair that broke the picture is ordered by name. The console's order, a barrier behind every dispatch, costs two thirds of the frame rate. Not done: a barrier wherever a dispatch reads or writes what an earlier dispatch of its list wrote (a diagnostics build already counts those, `barriers::unordered`); and whether the programs that clear or reset what the next ones fill (ray bins and counts, tile lists, indirect arguments) overlap them too, which could hand a later program a wild count or offset.
- A game pad that speaks only the Xbox protocol on USB and does not change its mode when a host begins that protocol stays unseen: macOS has no driver for it. (`larp.sh` begins the protocol, 4.10, which is enough for the GameSir G7 Pro tried here; which of its steps does it, the configuration, the claim or the first packet, is not known.)
- 29 compute programs do not translate (`malformed shader: no DXIL part`): the title's FSR 4 passes (`fsr4_model_v07_fp8_no_scale_pass<n>`), whose containers hold an `ACCC` part and no DXIL (`LARP_SHADER_SAVE_FAILED` wrote them out). Their dispatches are dropped.
- By night in a lit street the title's frames halve and the card is not full (6.2): what the frame then waits for is not known.
- `LARP_CARD_TIMES` has only zeros here (section 3), and the one run with it stood still twelve seconds into the world.
- With `D3DM_MTL4=0` host ray tracing refuses structures (their host size is larger than the range the title gave) and the one run stood still.
- Under the profile of 6.3 about half of the timestamp pairs are not answered inside their commit's time and are left out.

### 7.6 A process that does not finish exiting, and GPU memory nothing frees

Seen once (2026-12-08; macOS 27.2.1, D3DMetal 4.0 beta 3, a signed loader). A test start of the title that had seven hangs, a queue ignored and its queues made again twice in 75 seconds was ended as every test start is (`wineserver -k`, then its processes killed). Its Wine process never finished exiting: half an hour later `ps` still had it, as `(wine)` in state `E` with no memory of its own, and the launcher's pad helper behind it in the same state. From then on macOS released nothing its GPU driver held for any process that ended. Eleven more runs of the title each left their GPU memory behind, and with no game and no Wine running:

- the kernel counted 357,000 `AGXResource` and 342,000 `IOGPUBufferMemoryDescriptor` objects (`ioclasscount`), and they stayed;
- 119 GB of the 128 were in use, 62 GB of that in the compressor (87 GB before it), with no process above 0.6 GB, and the swap file was filling;
- the registry (`ioreg -l`) held connections marked inactive of 83 processes that no longer existed: the eleven `wine` with their `AGXDeviceUserClient` and `IOSurfaceRootUserClient`, their `explorer.exe` and `winedevice.exe`, the pad helpers, and processes that have nothing to do with the layer (a printing daemon's, Docker's). The teardown of connections stood still for the whole system.

The user saw it as "something eating the RAM". Only a restart of the Mac gives the memory back.

What it did to that evening's measurements: every start after that one ran on a Mac short of memory with a GPU driver in that state, and every one of them had hangs, whatever it was built from. They say nothing about which change brought the hangs. One had been blamed before that, on three runs against one: upstream's #2586 of that day (ten tiled shadow programs as lane pairs on 32-lane hosts, which an Apple GPU is), and it was taken out of this branch for a night.

After the restart (the next start of the Mac, the same sunlit morning scene, each start left alone for 75 s in the world): four starts of that tree and four with #2586 back, none of the eight with an error of the card's, at 13.7 to 15.5 of the title's frames a second, and the kernel's count of `AGXResource` back at 1,700 to 3,300 after each. So #2586 is in again, and that evening's hangs were the Mac's and not a change's, as far as starts left alone can say; the runs that had ended in the title's watchdog were being played. The first sign that evening had come an hour before the process stuck: `Impacting Interactivity` errors (`kIOGPUCommandBufferCallbackErrorImpactingInteractivity`), a kind not seen on this Mac until then, in runs after one under the GPU profile that had had six hangs.

What is done about it: `tools/macos/larp.sh run` looks for a Wine process still exiting after twenty seconds and does not start then (`larp_stuck_exit` in `env.sh`; `LARP_START_ANYWAY=1` starts all the same), tried against the stuck process itself. Not done: finding what the kernel waits for in such a process's end (its queues held work the card never finished, and the layer keeps a hung set of queues alive beside the new ones, 4.21), or a gentler end for a run whose queue is hung.

By hand:

```sh
ps -axo pid,stat,etime,comm | awk '$2 ~ /E/'        # a process that stays here is stuck in its exit
ioclasscount | tr ',' '\n' | grep -E 'AGXResource|IOGPUBufferMemoryDescriptor'   # hundreds of thousands with no game running
top -l 1 -n 0 | grep PhysMem                         # tens of GB in the compressor that no process owns
```

## 8. Not checked yet


VIctory-macOS, whose translator and GPU host share ancestry with this layer's, documents these differences of D3DMetal and Rosetta; none has been checked against larp's code:

- 64-bit atomics on typed resources are reported but left texels at zero there (the title's alpha prepasses use them).
- Depth bounds are reported but not applied; a sample's bias is ignored in compute shaders.
- `R32G32B32` typed buffer views read as `R32G32`; `R10G10B10_XR_BIAS` and the packed 2-byte formats are refused in castable format lists.
- Metal ends a draw whose pixels run long (about 50 ms), and a queue ignores work after its second such end (7.1 is the second half of that).
- Submissions racing a new view heap's fill lost their views.
- Buffer views are by element (section 3): whether D3DMetal takes one that ends past a buffer's first 4 GiB, as vkd3d-proton does and Microsoft's runtime does not, is not known.
- Reserved (tiled) buffers stay off under Wine (`LARP_WINE_NO_SPARSE`), as on Linux; D3DMetal reports tier 2 and they may work.
- Controllers (Wine's bus and SDL), the window and full screen, audio. (MetalFX behind D3DMetal's DLSS interface is in use since 4.22; NGX's frame generation there, and AMD's FSR libraries, were not tried.)
- Play past the first scene.

## 9. What the other Mac ports of this layer found

The tracker https://metalwatch-vi.github.io/ lists some thirty Mac ports for the title; most are built on VIctory, a code base of the same structure as this one, and several go through D3DMetal 4.0 beta 3 as we do. Their code, notes, issues and pull requests were read on 2026-12-07 for what bears on section 7. Five repositories were blocked on GitHub that day by a takedown, among them VIctory-macOS, Halfwave's fork and Ahmet's; they were read only as far as copies already on this Mac and live projects carrying the same code go, and nothing of them was fetched from archives. What follows is theirs, not measured here unless it says so.

**D3DMetal 4.0 beta 3, as they measured it**

| what | who, on what | here |
|---|---|---|
| A fence can reach its value with its event never set | VIctory (#50), 3r1 MetalBridge, MacBox GDK | taken: 4.14. Seen here: 8,192 of 146,729 waits in one run found the fence at its value with the event not set |
| A draw whose every pixel runs longer than about 50 ms is ended as a hang; a compute dispatch never is (29 s) | VIctory-macOS, M5 Pro | taken: 4.15. The compute half agrees with `order.exe kill` |
| After its second ended command buffer a queue ignores all work (`SubmissionsIgnored`), presents too; a new queue on the same device, and a new swap chain on it, run again | VIctory-macOS, 7 of 7 runs; with page faults on an M2 Pro the queue was replaced 8 times in 104 s and the picture kept updating | taken: 4.21 (a mark at every present, not at every submission). Seen here: two ignored queues in one run's first four minutes, each replaced, the title going on; 64 ended draws in a row did not make this Mac ignore a queue, page faults do |
| A mesh pipeline over 32 KiB that is made hangs the queue for good | VIctory-macOS #172 (M5 Max), MacBox GDK | taken: 4.16 |
| Lists submitted while another thread fills a new view heap with null views lose their views: reads give zeros, stores are dropped | VIctory-macOS #31: 62 failures in 100 test runs, none with submissions held off during the fill | not taken yet: `HostHeap::fill_null` fills the same way with nothing held |
| Command buffers do not keep what they name alive: an object released while committed work names it is walked by the driver | xcl-mac PR #4: 3 of 3 world loads ended in a kernel panic, 0 of 10 with every released object (heaps, descriptor heaps, pipelines, signatures) held until each queue passed a mark and 100 ms more; MacBox PR #3 | open: `host::retire` holds resources until the submissions running have finished; pipelines and heaps were not audited |
| A view slot changed to a texture made a moment ago, while lists handed in before it still run, is a page fault | measured on an RX 7900 XTX (`VICTORY_SHOW_AFTER`); not measured on a Mac by anyone | open; a run that settles every submission would test it |
| `WriteBufferImmediate` writes nothing; timestamp queries are not there; a read-back heap is copied where a custom-heap buffer is mapped directly | VIctory-macOS, 3r1 | not checked |
| 64-bit atomics on typed views leave the texels at zero, and a lock emulated around them can run a render pass for seconds (the system's report then says `MMU interrupt`) | MacBox GDK, BareMetalVI | open: the translator emits such atomics |
| With Wine's MSync a run can freeze with the title's main thread in a wait and D3DMetal idle | 3r1, macOS 27.2.1: 3 of 4 runs, 0 of 1 without | open: our Wine runs with MSync |
| An unsigned Wine loader makes MetalFX's temporal scaler time the GPU out | MacBox GDK PR #29 | our loader is unsigned (`codesign` says so); MetalFX is not used here |
| macOS 26.6.2 hangs the queue in 9 of 9 runs where 27.2.1 does in none | VIctory-macOS #928, M4 Pro | we are on 27.2.1 |

**Light without host ray tracing.** No port on the tracker uses host ray tracing through D3DMetal; one that tried calls it experimental ("non-watertight edges"). What they do instead: the rays answer "miss" and a small pass right after the title's `CS_ScreenProbes_TemporalResolve` overwrites the diffuse light with an estimate from the title's own `CS_CacheScreenSpaceRadiance` of the frame before, or with a level that follows the sky (`ambient.rs` in VIctory-macOS, Darner, MetVL and the native ports, GPL-3.0; a few small dispatches a frame). Or the title's own BVH builder and its walks run as compute (52 or 53 programs; 8 ms of GPU time a frame for the builder and 19 to 26 for the walks on an M4 Pro and an M5; off by default in the native ports, where it crashes at world entry). The first is the direct way to lit rooms here with `D3DM_SUPPORT_DXR=0`: the level that follows the sky is taken (4.17), the estimate from the frame before is not.

**Mesh programs over Metal's limit (7.3).** Every port that fits them does it by linking the mesh program to its pixel program: outputs and end channels the pixel shader does not read are left out (Darner `mesh_link.rs`, by the pixel shader's usage masks: "all 85 pairs ... fit that way"); elements that share a register become one and an element read with a gap becomes its read parts (VIctory-macOS, MacBox GDK); clip distances every export writes as a non-negative constant are left out (MacBox GDK `idle_clip`: the case of our last eleven). BareMetalVI needs no link for the rest: it draws such a program in four passes, each leaving out another block of vertices, so that each triangle is drawn once.

**Corner values in pixel shaders (7.4).** Nobody gets `GetAttributeAtVertex` through Metal; D3DMetal runs such a pipeline as a no-op. For vertex-shader pipelines a generated geometry shader passes P1 - P0 and P2 - P0 on as flat inputs (`emit/deltas.rs` in VIctory-macOS, MacBox GDK, VIvid); mesh pipelines are refused or get the provoking vertex's value.

**Speed that would carry over.** The 16-bit float narrowing with one add in place of the denormal branch, exact over all inputs (BareMetalVI `narrow16`: GPU 95-118 to 78-92 ms a frame there; the code here is the long form, and the short one made no difference on this route: 6.3). Resource barriers batched, because each ends a Metal encoder, and the layer's argument clamps hoisted ahead of a list (6,917 encoders a frame in one trace). The AMD-only instructions of the title rewritten where they first trap (about 3,000 traps a frame there). Their frame rates are not ahead of this branch's: the 20 to 41 fps on the tracker are at 720p or half render scale with rays missing.

**Two things to check in this layer's own code**, found by comparison: the mesh clamp makes a record of (n, 0, 0) empty (`indirect.rs`; MacBox GDK #66 had black sand from the same line and runs n groups), and upstream's open pull request #1482 bounds the ray query's `Proceed` loop, which has no end today.

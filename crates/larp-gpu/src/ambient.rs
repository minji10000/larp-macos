//! A least amount of indirect light: a stand-in for the title's ray-traced
//! one where no host ray tracing runs. From VIctory-macOS
//! (`victory-gpu/src/ambient.rs` at 3e9ce50, GPL-3.0-or-later), which took
//! it from Belobug's fork of VIctory (`victory-gpu/src/ambient.rs` at
//! 4f62c2a).
//!
//! The title's indirect diffuse light comes from probes it fills by tracing
//! rays. Without host ray tracing (`crate::rt`: the dispatches of the
//! programs translated with host queries are dropped) its program that
//! resolves them (`CS_ScreenProbes_TemporalResolve_*`) reads what was never
//! written, and whatever the sun does not reach directly is black. Right
//! after that program, its output is replaced by one light, the same
//! everywhere in a frame, darker in creases and under objects (worked out
//! from the depth image the program read). The title's own lighting then
//! applies it with the surfaces' colours. Replaced, not added: the result is
//! the next frame's history. After the program that writes the title's
//! reflections for the last time in a frame (`CS_UpdateHistory`), a second
//! pass of the same shader holds them to a part of that light: without rays
//! they are the sky's, unoccluded, on every glossy surface indoors.
//!
//! shortcut: the same light everywhere, from everywhere; never while host
//! ray tracing runs.
//!
//! The light's level and colour follow the sky dome the title draws for its
//! reflections (`ps_sky_paraboloid_reflection`): `gain * mean^power + least`
//! of the dome's mean. The fork's hand-set levels that looked right were
//! 0.07 at night, 0.3 at dusk and 1.4 at noon, with sky means of 0.001 at
//! night and 0.65 at dawn; one level for all hours either drowned the
//! title's own shadows or left what the sun does not reach black.
//!
//! What differs from VIctory-macOS's file:
//! - On by default on a Mac host, where host ray tracing is off by default
//!   (`docs/macos.md`); `LARP_AMBIENT=0` leaves the title's own output,
//!   `LARP_AMBIENT=1` turns the stand-in on on any host. Either way nothing
//!   is recorded while host ray tracing is made (`crate::rt::traces`).
//! - A title pipeline's role is found at its first dispatch or draw
//!   (`crate::pipeline::ambient_role`), by the names in its containers.
//! - The sky dome's mean is kept by a pass of its own at the present
//!   ([`mean`]), in three floats the light's pass reads. There the dome is
//!   bracketed from the layout the title's barriers left it in
//!   (`crate::barriers::bracket`); a title list, recorded before the lists
//!   ahead of it are submitted, does not know that layout. It also saves
//!   the 64 reads of the dome VIctory's shader made in every thread.
//! - The light image and the depth image are used in the layouts the
//!   title's program just used them in (unordered access, a shader's read):
//!   no texture barrier of the layer's.
//! - The file that tunes a running game (`LARP_AMBIENT_FILE`) is read in
//!   every build, names its settings by a word, and can turn the stand-in
//!   off and on.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use crate::ambient_set as set;
use crate::host::{Host, HostList, host};
use crate::object::This;
use crate::resource::HostTexture;

pub(crate) use set::{DEPTH, DRAWS_SKY, ENDS_REFLECTIONS, LIGHT, REFLECTIONS, RESOLVES};
pub(crate) use crate::ambient_estimate::{KEEPS, RADIANCE};

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// What `LARP_AMBIENT` asks, read once.
fn asked() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| set::asked(var("LARP_AMBIENT").as_deref()))
}

/// Whether the stand-in is wanted: what `LARP_AMBIENT` asks, and on a Mac
/// host where it asks nothing. Off, nothing here runs: no container is
/// searched for names and no pass is made.
pub(crate) fn wanted() -> bool {
    asked().unwrap_or_else(larp_core::host::on_macos)
}

/// Whether the stand-in records its passes now: wanted, not turned off in
/// `LARP_AMBIENT_FILE` or the settings menu, and no host ray tracing made,
/// or host ray tracing with the screen probes' rays switched to miss
/// (`crate::shader_replace::set_trace_family`): the light those rays bring
/// is then missing as it is without ray tracing.
pub(crate) fn on() -> bool {
    wanted() && !live().off && MENU.load(Relaxed) != MENU_OFF && (!crate::rt::traces() || probes_miss())
}

/// Whether the screen probes' rays all miss while host ray tracing runs.
fn probes_miss() -> bool {
    crate::shader_replace::rays_switch_live() && crate::shader_replace::trace_family_misses("probes") == Some(true)
}

/// What the settings menu's row chose ([`from_menu`]); 0 while it chose nothing.
static MENU: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
const MENU_ESTIMATE: u8 = 1;
const MENU_CONSTANT: u8 = 2;
const MENU_OFF: u8 = 3;

/// The settings menu's choice for the stand-in, from the next frame on:
/// `estimate`, `constant`, or `0` for none; anything else leaves it as
/// `LARP_AMBIENT` has it. It switches a stand-in that is wanted
/// ([`wanted`]): one `LARP_AMBIENT=0` turned off at the start has no passes
/// to switch on. `LARP_AMBIENT_FILE` goes first while its file says `mode`.
pub fn from_menu(choice: &str) {
    let to = match choice.trim() {
        "estimate" => MENU_ESTIMATE,
        "constant" => MENU_CONSTANT,
        "0" | "off" => MENU_OFF,
        _ => 0,
    };
    if MENU.swap(to, Relaxed) != to {
        tracing::info!(choice, "ambient light: set from the settings menu");
    }
}

/// Whether the stand-in is the estimate from the frame
/// (`crate::ambient_estimate`) and not the constant light: unless
/// `LARP_AMBIENT` says `constant`, or as the file says (`mode`).
pub(crate) fn estimates() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    let menu = match MENU.load(Relaxed) {
        MENU_ESTIMATE => Some(true),
        MENU_CONSTANT => Some(false),
        _ => None,
    };
    live().estimate.or(menu).unwrap_or_else(|| *ASKED.get_or_init(|| set::estimate_asked(var("LARP_AMBIENT").as_deref())))
}

/// Whether the sky dome's mean has been kept ([`mean`]).
pub(crate) fn mean_kept() -> bool {
    MEAN_KEPT.load(Relaxed)
}

/// What `LARP_AMBIENT_FILE=<file>` last set (`set::live`): the file is read
/// twice a second, to switch the stand-in and tune it by eye in a running
/// game. Nothing where the variable is unset.
static LIVE: Mutex<set::Live> = Mutex::new(set::Live {
    off: false,
    estimate: None,
    level: None,
    tint: None,
    follow: None,
    shade: None,
    keep: None,
    mix: None,
    floor: None,
});

pub(crate) fn live() -> set::Live {
    *LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts the thread that reads `LARP_AMBIENT_FILE`, if it names a file.
fn follow_file() {
    let Some(file) = std::env::var_os("LARP_AMBIENT_FILE").filter(|f| !f.is_empty()) else { return };
    let path = std::path::PathBuf::from(file);
    tracing::info!(file = %path.display(), "ambient light: its settings are read from a file twice a second (LARP_AMBIENT_FILE)");
    let read = move || {
        loop {
            let text = std::fs::read(&path).unwrap_or_default();
            let new = set::live(&String::from_utf8_lossy(&text));
            let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            if *live != new {
                tracing::info!(?new, "ambient light: set from the file");
                *live = new;
            }
            drop(live);
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    };
    if let Err(e) = std::thread::Builder::new().name("larp-ambient".into()).spawn(read) {
        tracing::warn!(error = %e, "ambient light: no thread to read its file");
    }
}

/// Says what may run, once, when the host device is ready, and makes the
/// passes: a view heap made later, with lists of other threads in flight,
/// can cost those lists their views under D3DMetal (VIctory-macOS issue
/// #31; that project holds submissions off while it makes one).
pub(crate) fn announce(host: &Host) {
    if !wanted() {
        return;
    }
    tracing::info!("{}", set::start_line(asked(), level(), shade(), keep(), follow()));
    let _ = passes(host);
    if estimates() {
        tracing::info!("{}", crate::ambient_estimate::start_line());
    }
    // (Also where the menu may ask for the estimate later: its passes are
    // made now, with no list of the title's in flight.)
    if estimates() || var("LARP_AMBIENT_FILE").is_some() || asked().is_none() {
        crate::ambient_estimate::prepare(host);
    }
    follow_file();
}

/// The hashes (as logged) of the containers found to be programs the
/// stand-in follows: each is said once.
static FOLLOWED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What the program of shader container `container` (`hash` as logged) of
/// stage `stage` is to the stand-in: bits of [`RESOLVES`] and its siblings;
/// 0 for nothing, and always while the stand-in is not wanted.
pub(crate) fn role_of(stage: &str, hash: &str, container: &[u8]) -> u8 {
    if !wanted() {
        return 0;
    }
    let role = set::role_of(stage, container);
    if role != 0 {
        let mut followed = FOLLOWED.lock().unwrap_or_else(|e| e.into_inner());
        if !followed.iter().any(|h| h == hash) {
            followed.push(hash.to_owned());
            tracing::info!(hash, "a program the ambient light follows: it {}", set::role_name(role));
        }
    }
    role
}

/// The level; 0 is no indirect diffuse light at all.
pub(crate) fn level() -> f32 {
    static LEVEL: OnceLock<f32> = OnceLock::new();
    live().level.unwrap_or_else(|| *LEVEL.get_or_init(|| set::level(var("LARP_AMBIENT_LEVEL").as_deref())))
}

/// The light's colour: warm white, or what `LARP_AMBIENT_TINT=r,g,b` gives.
pub(crate) fn tint() -> [f32; 3] {
    static SET: OnceLock<[f32; 3]> = OnceLock::new();
    live().tint.unwrap_or_else(|| *SET.get_or_init(|| set::tint(var("LARP_AMBIENT_TINT").as_deref())))
}

/// The most a reflection may hold, as a part of the ambient light's level:
/// `LARP_AMBIENT_REFLECT=<part>` (0.5 by default; 0 leaves the title's
/// reflections alone).
///
/// Without rays the reflections are the sky's, unoccluded, wherever a
/// surface is glossy: indoors a wooden floor, a counter and glass tops wore
/// a white glaze five to ten times brighter than anything in the room (the
/// fork's run ciel1, 2026-11-25).
/// shortcut: stands in for what the title's traced reflections would see.
pub(crate) fn keep() -> f32 {
    // (With host ray tracing the stand-in runs only for the probes' missing
    // light, `on`: reflections whose rays are traced then are left alone.)
    if crate::rt::traces() && crate::shader_replace::trace_family_misses("reflections") != Some(true) {
        return 0.0;
    }
    static SET: OnceLock<f32> = OnceLock::new();
    live().keep.unwrap_or_else(|| *SET.get_or_init(|| set::keep(var("LARP_AMBIENT_REFLECT").as_deref())))
}

/// Gain, least level and power with which the light follows the sky
/// (`LARP_AMBIENT_SKY`; `off` keeps the constant level). The power is under
/// one because the title's exposure follows the light: the sky's mean goes
/// from 0.001 at night to several units by day, the levels that look right
/// only from 0.07 to 1.4.
/// shortcut: the sky's mean stands in for the light the title's traced
/// probes would gather; indoors it is the sky's too.
pub(crate) fn follow() -> Option<[f32; 3]> {
    static SET: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    live().follow.unwrap_or_else(|| *SET.get_or_init(|| set::follow(var("LARP_AMBIENT_SKY").as_deref())))
}

/// How much less of the light reaches creases and corners, worked out from
/// the depth image alone (`LARP_AMBIENT_SHADE=s,r,n,t`).
/// shortcut: stands in for the occlusion the title's traced probes carry.
pub(crate) fn shade() -> [f32; 4] {
    static SET: OnceLock<[f32; 4]> = OnceLock::new();
    live().shade.unwrap_or_else(|| *SET.get_or_init(|| set::shade(var("LARP_AMBIENT_SHADE").as_deref())))
}

/// The sky dome the title's sky program last drew into: the host copy,
/// held, since the title's object may go at any time.
///
/// The program draws twice a frame, on two lists recorded at once: the dome
/// (128x128, R16G16B16A16_FLOAT) and another image of the sky (R11G11B10).
/// Following whichever was recorded last made the light jump between the
/// two, three times apart, from frame to frame (the fork's run don1,
/// 2026-11-25): only the first is taken.
static SKY_IMAGE: Mutex<Option<Arc<HostTexture>>> = Mutex::new(None);

/// Whether a pass has kept the sky's mean ([`mean`]): until one has, the
/// light has its constant level.
static MEAN_KEPT: AtomicBool = AtomicBool::new(false);

/// The sky program draws into the title texture `image`.
pub(crate) fn sky_drawn(image: usize) {
    if follow().is_none() {
        return;
    }
    let Some(copy) = crate::resource::host_copy(image as This) else { return };
    // SAFETY: a live resource.
    let d = unsafe { copy.texture.GetDesc() };
    let dome = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && (matches!(d.Format, DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R16G16B16A16_TYPELESS)
            || copy.casts().contains(&(DXGI_FORMAT_R16G16B16A16_FLOAT.0 as u32)));
    if !dome {
        return;
    }
    let mut held = SKY_IMAGE.lock().unwrap_or_else(|e| e.into_inner());
    if !held.as_ref().is_some_and(|h| Arc::ptr_eq(h, &copy)) {
        tracing::info!(
            format = d.Format.0,
            width = d.Width,
            height = d.Height,
            slices = d.DepthOrArraySize,
            "ambient light: the sky dome it follows"
        );
        *held = Some(copy);
    }
}

/// Groups of three views, used in turn: more than the passes of every list
/// in flight.
const SLOTS: u32 = 1024;

pub(crate) struct Passes {
    root: ID3D12RootSignature,
    /// The light's pass (`set::source`), and the pass that keeps the sky's
    /// mean (`set::mean_source`).
    light: ID3D12PipelineState,
    mean: ID3D12PipelineState,
    /// The sky's mean: three floats, written at the present and read by the
    /// light's passes of the lists submitted after it. A buffer has no
    /// layout, and each use is in a list of its own submission or behind a
    /// wait of the layer's.
    pub(crate) kept: ID3D12Resource,
    pub(crate) views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Passes {}
// SAFETY: as above.
unsafe impl Sync for Passes {}

/// The passes: compiled with the system's compiler (Wine's under Wine),
/// their root signature built here: the constants, then a table of one
/// unordered view (`u0`) and two shader views (`t0`, `t1`).
fn make(host: &Host) -> windows::core::Result<Passes> {
    let device = &host.device;
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
        RangeType: kind,
        NumDescriptors: count,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: at,
    };
    let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 2, 1)];
    let params = [
        crate::host::root_param_constants(0, set::CONSTANTS as u32),
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: ranges.len() as u32,
                    pDescriptorRanges: ranges.as_ptr(),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: std::ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    let light = crate::host::compile(&set::source(), s!("main"), s!("cs_5_1"))?;
    let mean = crate::host::compile(&set::mean_source(), s!("main"), s!("cs_5_1"))?;
    // SAFETY: the descriptions point at live parameters, ranges and code
    // through each call; the blob's bytes are used before it is dropped;
    // plain creations and queries.
    unsafe {
        let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
        let pipeline = |code: &[u8]| -> windows::core::Result<ID3D12PipelineState> {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
        };
        let (light, mean) = (pipeline(&light)?, pipeline(&mean)?);
        let mut kept: Option<ID3D12Resource> = None;
        device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            D3D12_HEAP_FLAG_NONE,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: KEPT_BYTES,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            },
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut kept,
        )?;
        let kept = kept.ok_or_else(windows::core::Error::empty)?;
        crate::host::name(&kept, || "ambient light: the sky's mean".into());
        let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: SLOTS * 3,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        })?;
        Ok(Passes {
            root,
            light,
            mean,
            kept,
            cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
            gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
            step: device.GetDescriptorHandleIncrementSize(kind),
            views,
            next: AtomicU32::new(0),
        })
    }
}

/// Bytes of the buffer that holds the sky's mean (three floats of them).
const KEPT_BYTES: u64 = 256;

/// The passes, made on first use; `None` if the host does not take them
/// (said once, with the compiler's messages).
pub(crate) fn passes(host: &Host) -> Option<&'static Passes> {
    static PASSES: OnceLock<Option<Passes>> = OnceLock::new();
    PASSES
        .get_or_init(|| {
            make(host).inspect_err(|e| tracing::warn!(error = %e, "no ambient light: its passes were not made")).ok()
        })
        .as_ref()
}

/// Passes recorded since the last report: the light's, the reflections',
/// the sky's mean's.
static RECORDED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The report's line (diagnostics builds), while the stand-in is wanted.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if !wanted() {
        return;
    }
    let [light, held, mean] = [0, 1, 2].map(|i| RECORDED[i].swap(0, Relaxed) as f64 / frames.max(1.0));
    tracing::debug!(
        "  ambient light (ours, in place of ray-traced indirect light) per frame: {light:.2} images lit, {held:.2} \
         of reflections held, {mean:.2} means of the sky dome kept; host ray tracing made: {}",
        crate::rt::traces(),
    );
}

/// The views of a group of three slots of the passes' heap, and its table.
pub(crate) struct Group {
    pub(crate) cpu: [D3D12_CPU_DESCRIPTOR_HANDLE; 3],
    pub(crate) table: D3D12_GPU_DESCRIPTOR_HANDLE,
}

pub(crate) fn group(p: &Passes) -> Group {
    let slot = p.next.fetch_add(1, Relaxed) % SLOTS * 3;
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: p.cpu + ((slot + at) * p.step) as usize };
    Group { cpu: [cpu(0), cpu(1), cpu(2)], table: D3D12_GPU_DESCRIPTOR_HANDLE { ptr: p.gpu + u64::from(slot * p.step) } }
}

/// A raw view of the buffer that holds the sky's mean, for a shader to read.
fn kept_read() -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV {
                FirstElement: 0,
                NumElements: (KEPT_BYTES / 4) as u32,
                StructureByteStride: 0,
                Flags: D3D12_BUFFER_SRV_FLAG_RAW,
            },
        },
    }
}

/// At the present, in the list `list` of the layer's own that goes with its
/// submission: keeps the mean of the sky dome the title last drew, for the
/// light's passes of the lists submitted after it. The dome is read between
/// barriers from and to the layouts its subresources have there. Leaves the
/// list with a view heap, compute root signature and pipeline of its own.
pub(crate) fn mean(host: &Host, list: &HostList) {
    if !on() || follow().is_none() {
        return;
    }
    let Some(sky) = SKY_IMAGE.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let Some(p) = passes(host) else { return };
    // SAFETY: a live resource.
    let d = unsafe { sky.texture.GetDesc() };
    let constants = set::constants(&set::Pass {
        level: 0.0,
        tint: [0.0; 3],
        shade: [0.0; 4],
        follow: [0.0; 3],
        held: 0.0,
        floor: 0.0,
        size: [d.Width as u32, d.Height],
    });
    let views = group(p);
    let (there, back) = crate::barriers::bracket(&sky, crate::barriers::ACCESS_SHADER_RESOURCE);
    list.keep(&sky.texture);
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "ambient light (ours): the sky dome's mean kept".to_owned());
    let l = &list.list;
    // SAFETY: an open list of ours; slots of our heap no list in flight
    // reads; the dome, kept by the list, and our buffer, heap, root
    // signature and pipeline, live as long as the process; constants of
    // the root signature's count.
    unsafe {
        host.device.CreateUnorderedAccessView(
            &p.kept,
            None::<&ID3D12Resource>,
            Some(&D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: 0,
                        NumElements: (KEPT_BYTES / 4) as u32,
                        StructureByteStride: 0,
                        CounterOffsetInBytes: 0,
                        Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                    },
                },
            }),
            views.cpu[0],
        );
        crate::shows::wrote(views.cpu[0], Some(&p.kept), "as the ambient light's view of the sky's mean");
        // The dome's first slice, in the format its program draws it in.
        host.device.CreateShaderResourceView(
            &sky.texture,
            Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                        MostDetailedMip: 0,
                        MipLevels: 1,
                        FirstArraySlice: 0,
                        ArraySize: 1,
                        PlaneSlice: 0,
                        ResourceMinLODClamp: 0.0,
                    },
                },
            }),
            views.cpu[1],
        );
        crate::shows::wrote(views.cpu[1], Some(&sky.texture), "as the ambient light's view of the sky dome");
        host.device.CreateShaderResourceView(&p.kept, Some(&kept_read()), views.cpu[2]);
        crate::shows::wrote(views.cpu[2], Some(&p.kept), "as the ambient light's view of the sky's mean");
        crate::barriers::record_textures(l, &there);
        l.SetDescriptorHeaps(&[Some(p.views.clone())]);
        l.SetComputeRootSignature(&p.root);
        l.SetPipelineState(&p.mean);
        l.SetComputeRoot32BitConstants(0, set::CONSTANTS as u32, constants.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, views.table);
        l.Dispatch(1, 1, 1);
        crate::barriers::record_textures(l, &back);
    }
    RECORDED[2].fetch_add(1, Relaxed);
    if !MEAN_KEPT.swap(true, Relaxed) {
        tracing::info!("ambient light follows the sky dome: its mean is kept at each present");
    }
}

/// Replaces what `light` holds by the ambient light, in `list`, after the
/// program that wrote it as an image. Whether it recorded anything (the
/// list's heaps, compute root signature and pipeline are then ours).
pub(crate) fn raise(list: &HostList, light: This, depth: Option<This>) -> bool {
    record(list, light, depth, 0.0)
}

/// Holds the reflections in `image` to a part of the ambient light, in
/// `list`, after the program that wrote them last. Whether it recorded
/// anything (the list's heaps, compute root signature and pipeline are then
/// ours).
pub(crate) fn hold(list: &HostList, image: This) -> bool {
    let held = keep();
    if held <= 0.0 || !record(list, image, None, held) {
        return false;
    }
    static HELD: std::sync::Once = std::sync::Once::new();
    HELD.call_once(|| tracing::info!(held, "ambient light: reflections held to a part of it"));
    true
}

/// The format a shader reads depth texture `depth` in, if it is one of the
/// light image's size (`size`): else the shading is left out.
pub(crate) fn depth_read(depth: &ID3D12Resource, size: (u64, u32)) -> Option<DXGI_FORMAT> {
    // SAFETY: a live resource.
    let d = unsafe { depth.GetDesc() };
    if (d.Width, d.Height) != size || d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D {
        return None;
    }
    match d.Format {
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS),
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_FLOAT => Some(DXGI_FORMAT_R32_FLOAT),
        _ => None,
    }
}

fn record(list: &HostList, light: This, depth: Option<This>, held: f32) -> bool {
    if !on() {
        return false;
    }
    let Some(host) = host() else {
        return false;
    };
    let Some(light) = crate::resource::host_copy(light) else {
        return false;
    };
    let Some(p) = passes(host) else {
        return false;
    };
    // SAFETY: a live resource.
    let d = unsafe { light.texture.GetDesc() };
    static REFUSED: std::sync::Once = std::sync::Once::new();
    // An image a 32-bit integer view can be made of: R9G9B9E5 has no
    // unordered access, so the title's own view of it is one.
    let whole = matches!(d.Format, DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_UINT)
        || light.casts().contains(&(DXGI_FORMAT_R32_UINT.0 as u32));
    if d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || !whole {
        REFUSED.call_once(|| {
            tracing::warn!(
                format = d.Format.0,
                dimension = d.Dimension.0,
                "no ambient light: its image is not one a 32-bit integer view can be made of"
            );
        });
        return false;
    }
    // The depth the resolve just read, in the layout it read it in.
    let depth = depth.and_then(crate::resource::host_resource).and_then(|t| Some((t, depth_read(t, (d.Width, d.Height))?)));
    let follow = follow().filter(|_| MEAN_KEPT.load(Relaxed));
    static FIRST: [std::sync::Once; 2] = [const { std::sync::Once::new() }; 2];
    FIRST[usize::from(held > 0.0)].call_once(|| {
        tracing::info!(
            level = level(),
            width = d.Width,
            height = d.Height,
            format = d.Format.0,
            shaded = depth.is_some(),
            "ambient light: the first image of {} it writes",
            if held > 0.0 { "reflections" } else { "indirect diffuse light" }
        );
    });
    let mut shade = shade();
    if depth.is_none() {
        shade[0] = 0.0;
    }
    let constants = set::constants(&set::Pass {
        level: level(),
        tint: tint(),
        shade,
        follow: follow.unwrap_or([0.0, 0.0, 1.0]),
        held,
        floor: 0.0,
        size: [d.Width as u32, d.Height],
    });
    let views = group(p);
    list.keep(&light.texture);
    if let Some((depth, _)) = depth {
        list.keep(depth);
    }
    crate::cardzones::own(list, "layer: the ambient light");
    #[cfg(feature = "diagnostics")]
    list.note_op(|| {
        if held > 0.0 {
            "ambient light (ours): reflections held to a part of it".to_owned()
        } else {
            "ambient light (ours): the indirect diffuse light replaced".to_owned()
        }
    });
    // The title's program wrote the image through unordered access just
    // before; ours reads and writes it the same way.
    crate::barriers::between_unordered(list);
    let l = &list.list;
    // SAFETY: an open list; slots of our heap no list in flight reads; the
    // image and the depth, kept by the list, and our buffer, heap, root
    // signature and pipeline, live as long as the process; constants of the
    // root signature's count.
    unsafe {
        host.device.CreateUnorderedAccessView(
            &light.texture,
            None::<&ID3D12Resource>,
            Some(&D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
            }),
            views.cpu[0],
        );
        crate::shows::wrote(views.cpu[0], Some(&light.texture), "as the ambient light's view of the image it writes");
        // A null view where there is no depth image: the shader reads none.
        host.device.CreateShaderResourceView(
            depth.map(|d| d.0),
            Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: depth.map_or(DXGI_FORMAT_R32_FLOAT, |d| d.1),
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, PlaneSlice: 0, ResourceMinLODClamp: 0.0 },
                },
            }),
            views.cpu[1],
        );
        crate::shows::wrote(views.cpu[1], depth.map(|d| d.0), "as the ambient light's view of the scene's depth");
        host.device.CreateShaderResourceView(&p.kept, Some(&kept_read()), views.cpu[2]);
        crate::shows::wrote(views.cpu[2], Some(&p.kept), "as the ambient light's view of the sky's mean");
        l.SetDescriptorHeaps(&[Some(p.views.clone())]);
        l.SetComputeRootSignature(&p.root);
        l.SetPipelineState(&p.light);
        l.SetComputeRoot32BitConstants(0, set::CONSTANTS as u32, constants.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, views.table);
        l.Dispatch((d.Width as u32).div_ceil(8), d.Height.div_ceil(8), 1);
    }
    crate::barriers::between_unordered(list);
    RECORDED[usize::from(held > 0.0)].fetch_add(1, Relaxed);
    true
}

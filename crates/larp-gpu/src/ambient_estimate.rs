//! A stand-in for the indirect light the title traces rays for, estimated
//! from the frame itself. From VIctory-macOS
//! (`victory-gpu/src/ambient_estimate.rs` at 3e9ce50, GPL-3.0-or-later),
//! which took it from avatarmanz's fork of VIctory (VIctory-7900XTX at
//! 9576c45f, after beloooo's constant). The stand-in of `crate::ambient`
//! unless `LARP_AMBIENT` says `constant`.
//!
//! The constant stand-in gives every point of the picture one light: flat
//! indoors, the same from every side. This one works the light out from
//! what is on screen, so it follows the hour, the room and its lamps:
//!
//! - The title keeps the light its visible surfaces send out, for its own
//!   screen traces (`CS_CacheScreenSpaceRadiance`, an R11G11B10_FLOAT image
//!   half the picture's size, written near the end of a frame). Right after
//!   that program, in the same host list, the image is averaged in 64x36
//!   cells of a buffer of ours, and a slow mean of all cells is moved a
//!   share of the way to this frame's ([`keep`]).
//! - Right after the program that resolves the screen probes (the next
//!   frame), the cells are placed in space by the depth image the resolve
//!   reads; at 160x90 points of the picture the cells' light is summed, each
//!   cell weighted by the share of the point's surroundings it covers, as a
//!   mean and a direction per colour; and every texel of the resolve's light
//!   image is given what lies between the four points around it, those at
//!   its own depth first, turned by its normal, a fifth of it the slow mean,
//!   darker in creases ([`raise`]).
//! - Reflections are held to a part of the light around the point seen
//!   ([`hold`]).
//!
//! What it assumes: what is not on screen sends out what is (with the slow
//! mean, so that turning into a dark corner is not black at once), and no
//! less than a floor, a share of the constant stand-in's light. No occlusion
//! but the creases'.
//! shortcut: stands in for the title's traced probes; never while host ray
//! tracing runs.
//!
//! What differs from VIctory-macOS's file:
//! - The light visible surfaces send out is read between two texture
//!   barriers of the layer's, from the unordered layout its program just
//!   wrote it in to a shader's read and back (`crate::barriers::around`).
//! - The floor's sky light is worked out from the sky dome's mean that
//!   `crate::ambient` keeps at the present, not from the dome.
//! - Each buffer has one raw view, and a wait of the layer's stands behind
//!   every pass: on this host a list's dispatches may run at once
//!   (`docs/macos.md`, 4.18).
//! - Nothing bounds what the air scatters, what the title's resolve left
//!   never counts, and there is no probe of the passes' cost.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use crate::ambient;
use crate::ambient_estimate_set as set;
use crate::host::{Host, HostList, host};
use crate::object::This;

pub(crate) use set::{KEEPS, RADIANCE};

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// How a texel's light is put together (`LARP_AMBIENT_MIX`).
fn mix() -> [f32; 4] {
    static SET: OnceLock<[f32; 4]> = OnceLock::new();
    ambient::live().mix.unwrap_or_else(|| *SET.get_or_init(|| set::mix(var("LARP_AMBIENT_MIX").as_deref())))
}

/// The least any texel gets, as a share of the constant stand-in's light
/// (`LARP_AMBIENT_FLOOR`).
fn floor() -> f32 {
    static SET: OnceLock<f32> = OnceLock::new();
    ambient::live().floor.unwrap_or_else(|| *SET.get_or_init(|| set::floor(var("LARP_AMBIENT_FLOOR").as_deref())))
}

struct Passes {
    root: ID3D12RootSignature,
    keep: ID3D12PipelineState,
    mean: ID3D12PipelineState,
    place: ID3D12PipelineState,
    gather: ID3D12PipelineState,
    raise: ID3D12PipelineState,
    hold: ID3D12PipelineState,
    /// The cells and the points (`set::SOURCE`): written by one frame's
    /// passes and read by the next's, each use behind a wait of the layer's
    /// or in a list of its own submission. A buffer has no layout.
    cells: ID3D12Resource,
    points: ID3D12Resource,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Passes {}
// SAFETY: as above.
unsafe impl Sync for Passes {}

/// The passes: compiled with the system's compiler (Wine's under Wine),
/// their root signature built here: the constants, a table of one unordered
/// view (`u0`) and one shader view (`t0`), then the two buffers (`u1`, `u2`)
/// and the sky dome's mean (`t1`) as root views.
fn make(host: &Host) -> windows::core::Result<Passes> {
    let device = &host.device;
    let range = |kind, at| D3D12_DESCRIPTOR_RANGE {
        RangeType: kind,
        NumDescriptors: 1,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: at,
    };
    let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 1)];
    let view = |kind, register| D3D12_ROOT_PARAMETER {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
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
        view(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
        view(D3D12_ROOT_PARAMETER_TYPE_UAV, 2),
        view(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: std::ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    // SAFETY: the descriptions point at live parameters, ranges and code
    // through each call; the blob's bytes are used before it is dropped;
    // plain creations.
    unsafe {
        let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
        let pipeline = |pass: &str| -> windows::core::Result<ID3D12PipelineState> {
            let code = crate::host::compile(&set::part(pass), s!("main"), s!("cs_5_1"))?;
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
        };
        let buffer = |bytes: u64, name: &'static str| -> windows::core::Result<ID3D12Resource> {
            let mut made: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: bytes,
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
                &mut made,
            )?;
            let made = made.ok_or_else(windows::core::Error::empty)?;
            crate::host::name(&made, || name.into());
            Ok(made)
        };
        Ok(Passes {
            keep: pipeline(set::KEEP)?,
            mean: pipeline(set::MEAN)?,
            place: pipeline(set::PLACE)?,
            gather: pipeline(set::GATHER)?,
            raise: pipeline(set::RAISE)?,
            hold: pipeline(set::HOLD)?,
            cells: buffer(set::CELL_BYTES, "ambient estimate: the cells")?,
            points: buffer(set::POINT_BYTES, "ambient estimate: the points")?,
            root,
        })
    }
}

/// The passes, made on first use; `None` if the host does not take them
/// (said once, with the compiler's messages).
fn passes(host: &Host) -> Option<&'static Passes> {
    static PASSES: OnceLock<Option<Passes>> = OnceLock::new();
    PASSES
        .get_or_init(|| {
            make(host)
                .inspect_err(|e| tracing::warn!(error = %e, "no ambient estimate: its passes were not made; the constant light stands in"))
                .ok()
        })
        .as_ref()
}

/// The line said at start where the stand-in is the estimate.
pub(crate) fn start_line() -> String {
    crate::ambient_set::estimate_line(floor(), mix())
}

/// Makes the passes when the host device is ready, if the estimate is asked
/// for (`crate::ambient::announce`).
pub(crate) fn prepare(host: &Host) {
    let _ = passes(host);
}

/// Whether the light the picture sends out has been kept: until it has, the
/// constant stand-in's passes run.
static KEPT: AtomicBool = AtomicBool::new(false);
/// When it was last kept, for the slow mean's share of the way.
static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// Passes recorded since the last report: keepings, images lit, reflections held.
static RECORDED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The report's line (diagnostics builds), while the estimate is asked for.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if !ambient::estimates() {
        return;
    }
    let [kept, lit, held] = [0, 1, 2].map(|i| RECORDED[i].swap(0, Relaxed) as f64 / frames.max(1.0));
    tracing::debug!(
        "  ambient estimate (ours) per frame: {kept:.2} keepings of the picture's light, {lit:.2} images lit, {held:.2} \
         of reflections held"
    );
}

/// What every pass is given, for an image of `size`.
fn pass(size: [u32; 2], no_depth: bool, follow: f32, dt: f32, held: f32) -> [u32; set::CONSTANTS] {
    let (sky, floor) = set::floor_of(floor(), ambient::level(), ambient::tint(), ambient::follow(), ambient::mean_kept());
    set::constants(&set::Pass {
        level: 1.0,
        shade: ambient::shade(),
        follow,
        jump: set::JUMP,
        dt,
        size,
        no_depth,
        held,
        mix: mix(),
        sky,
        floor,
    })
}

/// A null view of an image, where a pass names no unordered view: nothing
/// stale stays in the slot.
unsafe fn null_image(host: &Host, at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    // SAFETY: a slot of the passes' heap; a null resource with a description.
    unsafe {
        host.device.CreateUnorderedAccessView(
            None::<&ID3D12Resource>,
            None::<&ID3D12Resource>,
            Some(&D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
            }),
            at,
        );
    }
    crate::shows::wrote(at, None, "as the ambient estimate's empty view");
}

/// Sets the passes' heap, root signature, constants, table and root views
/// on `list`.
unsafe fn bind(list: &HostList, e: &Passes, heap: &ambient::Passes, table: D3D12_GPU_DESCRIPTOR_HANDLE, constants: &[u32; set::CONSTANTS]) {
    let l = &list.list;
    // SAFETY: an open list; our heap, root signature and buffers, live as
    // long as the process; constants of the root signature's count.
    unsafe {
        l.SetDescriptorHeaps(&[Some(heap.views.clone())]);
        l.SetComputeRootSignature(&e.root);
        l.SetComputeRoot32BitConstants(0, set::CONSTANTS as u32, constants.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, table);
        l.SetComputeRootUnorderedAccessView(2, e.cells.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(3, e.points.GetGPUVirtualAddress());
        l.SetComputeRootShaderResourceView(4, heap.kept.GetGPUVirtualAddress());
    }
}

/// Keeps the light the picture sends out, which the title's program just
/// wrote to `radiance`, in `list`: the cells' means and the slow mean of
/// all. Whether it recorded anything (the list's heaps, compute root
/// signature and pipeline are then ours).
pub(crate) fn keep(list: &HostList, radiance: This) -> bool {
    let Some(host) = host() else { return false };
    let (Some(e), Some(heap)) = (passes(host), ambient::passes(host)) else { return false };
    let Some(image) = crate::resource::host_copy(radiance) else { return false };
    // SAFETY: a live resource.
    let d = unsafe { image.texture.GetDesc() };
    let reads = d.Format == DXGI_FORMAT_R11G11B10_FLOAT || image.casts().contains(&(DXGI_FORMAT_R11G11B10_FLOAT.0 as u32));
    if d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || !reads {
        static REFUSED: std::sync::Once = std::sync::Once::new();
        REFUSED.call_once(|| {
            tracing::warn!(
                format = d.Format.0,
                dimension = d.Dimension.0,
                "no ambient estimate: the light the picture sends out is not an R11G11B10 image; the constant light stands in"
            );
        });
        return false;
    }
    let since = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        let since = last.map(|was| now.duration_since(was).as_millis() as u64);
        *last = Some(now);
        since
    };
    let ms = set::frame_ms(since);
    let constants = pass([d.Width as u32, d.Height], true, set::follow(ms), ms / 1000.0, 0.0);
    let views = ambient::group(heap);
    // Its program wrote it through unordered access; ours reads it as a
    // shader's resource, between the two barriers.
    let [there, back] = crate::barriers::around(
        &image.texture,
        [0; 6],
        crate::barriers::LAYOUT_UNORDERED_ACCESS,
        crate::barriers::ACCESS_SHADER_RESOURCE,
    );
    list.keep(&image.texture);
    crate::cardzones::own(list, "layer: the ambient estimate");
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "ambient estimate (ours): the picture's light kept in cells, and their slow mean".to_owned());
    let l = &list.list;
    // SAFETY: an open list; slots of the passes' heap no list in flight
    // reads; the image, kept by the list; our pipelines.
    unsafe {
        null_image(host, views.cpu[0]);
        host.device.CreateShaderResourceView(
            &image.texture,
            Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R11G11B10_FLOAT,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, PlaneSlice: 0, ResourceMinLODClamp: 0.0 },
                },
            }),
            views.cpu[1],
        );
        crate::shows::wrote(views.cpu[1], Some(&image.texture), "as the ambient estimate's view of the picture's light");
        crate::barriers::record_textures(l, &[there]);
        bind(list, e, heap, views.table, &constants);
        l.SetPipelineState(&e.keep);
        l.Dispatch(set::CX / 8, set::CY / 4, 1);
    }
    crate::barriers::between_unordered(list);
    // SAFETY: as above.
    unsafe {
        l.SetPipelineState(&e.mean);
        l.Dispatch(1, 1, 1);
    }
    crate::barriers::between_unordered(list);
    crate::barriers::record_textures(l, &[back]);
    RECORDED[0].fetch_add(1, Relaxed);
    if !KEPT.swap(true, Relaxed) {
        tracing::info!(width = d.Width, height = d.Height, format = d.Format.0, "ambient estimate: the first light of the picture it keeps");
    }
    true
}

/// Replaces what `light` holds by the estimate, in `list`, after the
/// program that wrote it as an image; by the constant light until the
/// picture's light has been kept. Whether it recorded anything.
pub(crate) fn raise(list: &HostList, light: This, depth: Option<This>) -> bool {
    if !KEPT.load(Relaxed) {
        return ambient::raise(list, light, depth);
    }
    record(list, light, depth, 0.0)
}

/// Holds the reflections in `image` to a part of the light around the point
/// seen there, in `list`, after the program that wrote them last. Whether
/// it recorded anything.
pub(crate) fn hold(list: &HostList, image: This) -> bool {
    if !KEPT.load(Relaxed) {
        return ambient::hold(list, image);
    }
    let held = ambient::keep();
    held > 0.0 && record(list, image, None, held)
}

fn record(list: &HostList, light: This, depth: Option<This>, held: f32) -> bool {
    let Some(host) = host() else { return false };
    let (Some(e), Some(heap)) = (passes(host), ambient::passes(host)) else { return false };
    let Some(light) = crate::resource::host_copy(light) else { return false };
    // SAFETY: a live resource.
    let d = unsafe { light.texture.GetDesc() };
    let whole = matches!(d.Format, DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_UINT)
        || light.casts().contains(&(DXGI_FORMAT_R32_UINT.0 as u32));
    if d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || !whole {
        return false;
    }
    let depth = depth
        .and_then(crate::resource::host_resource)
        .and_then(|t| Some((t, ambient::depth_read(t, (d.Width, d.Height))?)));
    let lights = held <= 0.0;
    let constants = pass([d.Width as u32, d.Height], depth.is_none(), 0.0, 0.0, held);
    let views = ambient::group(heap);
    list.keep(&light.texture);
    if let Some((depth, _)) = depth {
        list.keep(depth);
    }
    crate::cardzones::own(list, "layer: the ambient estimate");
    #[cfg(feature = "diagnostics")]
    list.note_op(|| {
        if lights {
            "ambient estimate (ours): the indirect diffuse light replaced".to_owned()
        } else {
            "ambient estimate (ours): reflections held to the light around".to_owned()
        }
    });
    // The title's program wrote the image through unordered access just
    // before; ours reads and writes it the same way.
    crate::barriers::between_unordered(list);
    let l = &list.list;
    // SAFETY: an open list; slots of the passes' heap no list in flight
    // reads; the image and the depth, kept by the list; our pipelines.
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
        crate::shows::wrote(views.cpu[0], Some(&light.texture), "as the ambient estimate's view of the image it writes");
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
        crate::shows::wrote(views.cpu[1], depth.map(|d| d.0), "as the ambient estimate's view of the scene's depth");
        bind(list, e, heap, views.table, &constants);
    }
    if lights {
        if depth.is_some() {
            // Where the cells are, then the light around at the points.
            // SAFETY: as above.
            unsafe {
                l.SetPipelineState(&e.place);
                l.Dispatch(set::CX / 8, set::CY / 4, 1);
            }
            crate::barriers::between_unordered(list);
            // SAFETY: as above.
            unsafe {
                l.SetPipelineState(&e.gather);
                l.Dispatch(set::PX / 8, set::PY / 2, 1);
            }
            crate::barriers::between_unordered(list);
        }
        // SAFETY: as above.
        unsafe {
            l.SetPipelineState(&e.raise);
            l.Dispatch((d.Width as u32).div_ceil(8), d.Height.div_ceil(8), 1);
        }
        static FIRST: std::sync::Once = std::sync::Once::new();
        FIRST.call_once(|| {
            tracing::info!(
                width = d.Width,
                height = d.Height,
                shaded = depth.is_some(),
                "ambient estimate: the first image of indirect diffuse light it writes"
            );
        });
    } else {
        // SAFETY: as above.
        unsafe {
            l.SetPipelineState(&e.hold);
            l.Dispatch((d.Width as u32).div_ceil(8), d.Height.div_ceil(8), 1);
        }
    }
    crate::barriers::between_unordered(list);
    RECORDED[if lights { 1 } else { 2 }].fetch_add(1, Relaxed);
    true
}

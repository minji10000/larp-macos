//! What Apple's D3DMetal does where D3D12 leaves a host to itself, or where the layer rests on
//! what Windows drivers do (docs/macos.md, 4.11 and 7.1). Built for Windows and run under Wine:
//!
//!   cd tools/macos/probes/order && cargo build --target x86_64-pc-windows-gnullvm
//!   wine target/x86_64-pc-windows-gnullvm/debug/order.exe [rounds] [groups]
//!       lists of one call and of two: does the second read what the first copied?
//!   wine .../order.exe [rounds] [groups] queues
//!       the same across two queues, with and without a wait for the first's fence
//!   wine .../order.exe nulls <0|1> <byte> <read|store>
//!       a read or store through a view of 4096 bytes (0) or a null view (1), in a table;
//!       ORDERTEST_TYPED=1: through typed views (`Buffer<float4>`), at an element's index
//!   wine .../order.exe texload <x> <y> <level>
//!       a texture's Load past its edges or at a level it does not have
//!   wine .../order.exe rootview <valid|null> <byte> <read|store>
//!       the same through a root view; ORDERTEST_DXIL=<folder> takes probe.dxil and put.dxil
//!       (the two programs of `ROOTS` compiled to DXIL) in place of DXBC
//!
//!   wine .../order.exe ngx [feature]
//!       what the host's NGX core says it has (on a Mac: Apple's, on MetalFX), and whether it
//!       makes DLSS (1), frame generation (11) and ray reconstruction (13) on this device
//!
//!   wine .../order.exe bias
//!       a sampler's level bias (MipLODBias), which a title sets below zero while an upscaler
//!       renders small: is it applied to a draw's Sample, from a sampler heap and from a static
//!       sampler, and to SampleLevel? And SampleBias with a plain sampler beside them
//!
//!   wine .../order.exe stopped [tries] [seconds]
//!       draws macOS ends as hangs until their queue runs nothing more: does a queue made
//!       before then run work, and one made after?
//!
//!   wine .../order.exe kill <seconds> <loops> <groups> <dispatches a list> <barriers 0..3> <other queues>
//!       compute passes of chosen length while other queues of the process make the card
//!       go from one to another: is every one finished, and how long does a list take?
//!
//!   wine .../order.exe rays <case> <ray> <seconds> <groups>
//!       ray queries at what a view slot can hold where a structure is expected, at geometry
//!       and instances as unfilled data leaves them, and with rays D3D12 leaves undefined
//!       (the cases are listed at the mode, the rays in `rays.hlsl`); needs rays.dxil in
//!       ORDERTEST_DXIL and D3DM_SUPPORT_DXR=1. As the title's programs ask them:
//!       ORDERTEST_RAYFLAGS=<n> the ray's flags, ORDERTEST_NONOPAQUE=1 geometry whose every
//!       triangle is a candidate, ORDERTEST_MOST=<n> the passes a candidate loop may make
//!       (8 unless set; a title's has no such end), ORDERTEST_COMMIT=<n> and ORDERTEST_ABORT=1
//!       a loop that commits its nth candidate and ends the query, ORDERTEST_REFIT=<kind> the
//!       bottom level updated in place by every list (ORDERTEST_REFIT_TOP=1: and the top
//!       level built again). It prints the longest candidate loop and how many rays the
//!       loop's own end ended
//!
//! One case a process for the last four: a fault ends more than the case.
//!
//! The first: does work on a D3D12 queue see what earlier lists on the same queue wrote?
//!
//! Each round: list A copies a record the CPU just wrote (upload buffer) into a buffer on the
//! card, behind a heavy dispatch of its own (so the copy comes late); list B, submitted after
//! it, reads that buffer: a dispatch copies its first word out, and an indirect dispatch runs
//! as many groups as it says (each adds one to a counter). Everything else is waited for with
//! the queue idle, so the only order in question is A's copy before B's reads.
//! D3D12 promises it across `ExecuteCommandLists` calls with no barrier at all.
use std::mem::ManuallyDrop;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{Interface, PCSTR, s};

const SOURCE: &str = r#"
StructuredBuffer<uint> src : register(t0);
RWStructuredBuffer<uint> dst : register(u0);
[numthreads(1, 1, 1)] void copy(uint3 id : SV_DispatchThreadID) { dst[0] = src[0]; }
[numthreads(1, 1, 1)] void count(uint3 id : SV_DispatchThreadID) { uint was; InterlockedAdd(dst[1], 1u, was); }
[numthreads(64, 1, 1)] void heavy(uint3 id : SV_DispatchThreadID) {
    uint x = id.x;
    for (uint i = 0; i < 2048u; i++) x = x * 1664525u + 1013904223u;
    dst[16 + (id.x & 1023u)] = x;
}
"#;

unsafe fn buffer(device: &ID3D12Device, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let props = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if heap == D3D12_HEAP_TYPE_DEFAULT { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE },
        ..Default::default()
    };
    let mut r: Option<ID3D12Resource> = None;
    unsafe { device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r) }.expect("a buffer");
    r.unwrap()
}

unsafe fn transition(r: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: unsafe { std::mem::transmute_copy(r) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: from,
                StateAfter: to,
            }),
        },
    }
}

unsafe fn compile(device: &ID3D12Device, root: &ID3D12RootSignature, entry: PCSTR) -> ID3D12PipelineState {
    let mut code = None;
    let mut errors = None;
    let done = unsafe { D3DCompile(SOURCE.as_ptr().cast(), SOURCE.len(), s!("order"), None, None, entry, s!("cs_5_1"), 0, 0, &mut code, Some(&mut errors)) };
    if let Err(e) = done {
        let text = errors.map(|b: ID3DBlob| unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned() });
        panic!("the shader did not compile: {e} {text:?}");
    }
    let code: ID3DBlob = code.unwrap();
    unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.GetBufferPointer(), BytecodeLength: code.GetBufferSize() },
            ..Default::default()
        })
    }
    .expect("a pipeline")
}

struct Gpu {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    signalled: u64,
}

impl Gpu {
    unsafe fn list(&self) -> (ID3D12CommandAllocator, ID3D12GraphicsCommandList) {
        let allocator: ID3D12CommandAllocator = unsafe { self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) }.unwrap();
        let list: ID3D12GraphicsCommandList = unsafe { self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None) }.unwrap();
        unsafe { list.Close() }.unwrap();
        (allocator, list)
    }
    unsafe fn run(&self, lists: &[&ID3D12GraphicsCommandList]) {
        let lists: Vec<Option<ID3D12CommandList>> = lists.iter().map(|l| Some(l.cast().unwrap())).collect();
        unsafe { self.queue.ExecuteCommandLists(&lists) };
    }
    unsafe fn idle(&mut self) {
        self.signalled += 1;
        unsafe { self.queue.Signal(&self.fence, self.signalled) }.unwrap();
        while unsafe { self.fence.GetCompletedValue() } < self.signalled {
            std::thread::yield_now();
        }
    }
}

/// What list B records ahead of its reads.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Barrier {
    None,
    /// The title's: compute before, compute and execute-indirect after.
    ComputeToIndirect,
    /// Everything before, everything after.
    Full,
    /// Copies before, compute and execute-indirect after.
    CopyToIndirect,
    /// A legacy UAV barrier naming no resource.
    LegacyUav,
}

fn main() {
    unsafe {
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a device");
        let device = device.unwrap();
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut gpu = Gpu { device: device.clone(), queue, fence, signalled: 0 };

        // A sampler's level bias. A texture of 256x256 whose level n holds (n + 1) x 25 of 255
        // everywhere is drawn over a target of 64x64, four texels to a pixel: level 2 with no
        // bias, by a trilinear sampler, so what is read back says which level was sampled.
        if std::env::args().nth(1).as_deref() == Some("bias") {
            const LEVELS: usize = 9;
            let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
            let texture_desc = |width: u64, levels: u16, flags| D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: width,
                Height: width as u32,
                DepthOrArraySize: 1,
                MipLevels: levels,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            };
            let default = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = texture_desc(256, LEVELS as u16, D3D12_RESOURCE_FLAG_NONE);
            let mut texture: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&default, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut texture).expect("a texture");
            let texture = texture.unwrap();
            let mut layouts = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); LEVELS];
            let mut total = 0u64;
            device.GetCopyableFootprints(&desc, 0, LEVELS as u32, 0, Some(layouts.as_mut_ptr()), None, None, Some(&mut total));
            let upload = buffer(&device, total, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut data = std::ptr::null_mut();
            upload.Map(0, None, Some(&mut data)).unwrap();
            for (level, layout) in layouts.iter().enumerate() {
                let rows = layout.Footprint.RowPitch as usize * layout.Footprint.Height as usize;
                std::slice::from_raw_parts_mut(data.cast::<u8>().add(layout.Offset as usize), rows).fill((level as u8 + 1) * 25);
            }
            upload.Unmap(0, None);
            let target_desc = texture_desc(64, 1, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
            let mut target: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&default, D3D12_HEAP_FLAG_NONE, &target_desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target).expect("a target");
            let target = target.unwrap();
            let mut target_layout = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
            let mut target_bytes = 0u64;
            device.GetCopyableFootprints(&target_desc, 0, 1, 0, Some(&mut target_layout), None, None, Some(&mut target_bytes));
            let back = buffer(&device, target_bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let heap = |kind, count, shown: bool| -> ID3D12DescriptorHeap {
                device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: kind,
                        NumDescriptors: count,
                        Flags: if shown { D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE } else { D3D12_DESCRIPTOR_HEAP_FLAG_NONE },
                        NodeMask: 0,
                    })
                    .expect("a descriptor heap")
            };
            let targets = heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1, false);
            device.CreateRenderTargetView(&target, None, targets.GetCPUDescriptorHandleForHeapStart());
            let views = heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 1, true);
            device.CreateShaderResourceView(&texture, None, views.GetCPUDescriptorHandleForHeapStart());
            let samplers = heap(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, 2, true);
            let sampler_step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER) as usize;
            let source = r#"
Texture2D<float4> tex : register(t0);
SamplerState biased : register(s0);
SamplerState plain : register(s1);
SamplerState fixed_biased : register(s2);
cbuffer C : register(b0) { float shader_bias; float level; float pad0; float pad1; };
struct V { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
V vs(uint id : SV_VertexID) {
    V v;
    v.uv = float2((id << 1) & 2, id & 2);
    v.pos = float4(v.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return v;
}
float4 ps(V v) : SV_Target {
    return float4(tex.Sample(biased, v.uv).r, tex.Sample(fixed_biased, v.uv).r, tex.SampleBias(plain, v.uv, shader_bias).r,
                  tex.SampleLevel(biased, v.uv, level).r);
}
"#;
            let stage = |entry: PCSTR, model: PCSTR| -> ID3DBlob {
                let mut code = None;
                let mut errors = None;
                let done = D3DCompile(source.as_ptr().cast(), source.len(), s!("bias"), None, None, entry, model, 0, 0, &mut code, Some(&mut errors));
                if let Err(e) = done {
                    let text = errors.map(|b: ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned());
                    panic!("the shader did not compile: {e} {text:?}");
                }
                code.unwrap()
            };
            let (vs, ps) = (stage(s!("vs"), s!("vs_5_1")), stage(s!("ps"), s!("ps_5_1")));
            let sampler = |bias: f32| D3D12_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                MipLODBias: bias,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
                BorderColor: [0.0; 4],
                MinLOD: 0.0,
                MaxLOD: 1000.0,
            };
            // Which level a value read back is: (n + 1) x 25 of 255, between two levels a part of each.
            let level_of = |value: u8| value as f32 / 25.0 - 1.0;
            println!("a sampler's level bias: a draw of a 256x256 texture at four texels to a pixel (level 2 with no bias)");
            println!("  bias | Sample, sampler heap | Sample, static sampler | SampleBias, plain sampler | SampleLevel 2, sampler heap");
            for bias in [-3.0f32, -2.0, -1.585, -1.0, -0.5, 0.0, 1.0, 2.0] {
                let slot = samplers.GetCPUDescriptorHandleForHeapStart();
                device.CreateSampler(&sampler(bias), slot);
                device.CreateSampler(&sampler(0.0), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: slot.ptr + sampler_step });
                let view_range = D3D12_DESCRIPTOR_RANGE {
                    RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                    NumDescriptors: 1,
                    BaseShaderRegister: 0,
                    RegisterSpace: 0,
                    OffsetInDescriptorsFromTableStart: 0,
                };
                let sampler_range = D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER, NumDescriptors: 2, ..view_range };
                let table = |range: &D3D12_DESCRIPTOR_RANGE| D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: range } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                };
                let params = [
                    table(&view_range),
                    table(&sampler_range),
                    D3D12_ROOT_PARAMETER {
                        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                        Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 4 } },
                        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                    },
                ];
                let plain = sampler(bias);
                let fixed = D3D12_STATIC_SAMPLER_DESC {
                    Filter: plain.Filter,
                    AddressU: plain.AddressU,
                    AddressV: plain.AddressV,
                    AddressW: plain.AddressW,
                    MipLODBias: bias,
                    MaxAnisotropy: 1,
                    ComparisonFunc: plain.ComparisonFunc,
                    BorderColor: D3D12_STATIC_BORDER_COLOR_TRANSPARENT_BLACK,
                    MinLOD: 0.0,
                    MaxLOD: 1000.0,
                    ShaderRegister: 2,
                    RegisterSpace: 0,
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                };
                let root_desc = D3D12_ROOT_SIGNATURE_DESC {
                    NumParameters: params.len() as u32,
                    pParameters: params.as_ptr(),
                    NumStaticSamplers: 1,
                    pStaticSamplers: &fixed,
                    Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
                };
                let mut blob: Option<ID3DBlob> = None;
                D3D12SerializeRootSignature(&root_desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("a root signature");
                let blob = blob.unwrap();
                let root: ID3D12RootSignature =
                    device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
                let mut pipeline = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    VS: D3D12_SHADER_BYTECODE { pShaderBytecode: vs.GetBufferPointer(), BytecodeLength: vs.GetBufferSize() },
                    PS: D3D12_SHADER_BYTECODE { pShaderBytecode: ps.GetBufferPointer(), BytecodeLength: ps.GetBufferSize() },
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, DepthClipEnable: true.into(), ..Default::default() },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                };
                pipeline.RTVFormats[0] = format;
                pipeline.BlendState.RenderTarget[0].RenderTargetWriteMask = 15;
                let pso: ID3D12PipelineState = device.CreateGraphicsPipelineState(&pipeline).expect("the draw's pipeline");
                let (allocator, list) = gpu.list();
                list.Reset(&allocator, None).unwrap();
                if bias == -3.0 {
                    for (level, layout) in layouts.iter().enumerate() {
                        let to = D3D12_TEXTURE_COPY_LOCATION {
                            pResource: std::mem::transmute_copy(&texture),
                            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: level as u32 },
                        };
                        let from = D3D12_TEXTURE_COPY_LOCATION {
                            pResource: std::mem::transmute_copy(&upload),
                            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *layout },
                        };
                        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                    }
                    list.ResourceBarrier(&[transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
                } else {
                    list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
                }
                let target_view = targets.GetCPUDescriptorHandleForHeapStart();
                list.OMSetRenderTargets(1, Some(&target_view), false, None);
                list.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: 64.0, Height: 64.0, MinDepth: 0.0, MaxDepth: 1.0 }]);
                list.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: 64, bottom: 64 }]);
                list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                list.SetGraphicsRootSignature(&root);
                list.SetPipelineState(&pso);
                list.SetDescriptorHeaps(&[Some(views.clone()), Some(samplers.clone())]);
                list.SetGraphicsRootDescriptorTable(0, views.GetGPUDescriptorHandleForHeapStart());
                list.SetGraphicsRootDescriptorTable(1, samplers.GetGPUDescriptorHandleForHeapStart());
                let constants = [bias.to_bits(), 2.0f32.to_bits(), 0, 0];
                list.SetGraphicsRoot32BitConstants(2, 4, constants.as_ptr().cast(), 0);
                list.DrawInstanced(3, 1, 0, 0);
                list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&back),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: target_layout },
                };
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&target),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                list.Close().unwrap();
                gpu.run(&[&list]);
                gpu.idle();
                let mut data = std::ptr::null_mut();
                back.Map(0, None, Some(&mut data)).unwrap();
                let at = target_layout.Offset as usize + 32 * target_layout.Footprint.RowPitch as usize + 32 * 4;
                let pixel = std::slice::from_raw_parts(data.cast::<u8>().add(at), 4).to_vec();
                back.Unmap(0, None);
                println!(
                    "  {bias:5.2} | level {:5.2} (wanted {:4.2}) | level {:5.2} | level {:5.2} | level {:5.2}",
                    level_of(pixel[0]),
                    (2.0 + bias).max(0.0),
                    level_of(pixel[1]),
                    level_of(pixel[2]),
                    level_of(pixel[3]),
                );
            }
            return;
        }

        // Is a compute pass the card is told to stop always stopped in time? Lists of
        // dispatches of one program on this queue for some seconds, each waited for, while
        // (with pressure) other queues of the process send small compute work of their own as
        // fast as it runs, so that the card goes from one to the other all the time.
        // `kill <seconds> <loops> <groups> <dispatches a list> <barriers 0|1|2|3> <other queues>`:
        // each thread turns `loops` times; with barriers it then stores to group memory,
        // waits for its group (twice) and reads a neighbour's word, as the title's programs
        // and the layer's clamp do. 2: a quarter of the group's threads have left by then;
        // 3: they skip the waits by a branch. D3D12 leaves both undefined.
        // What the host makes of values that are no number, and of the operations a title's
        // shaders bound them with (`nan.hlsl`, as DXIL in the folder ORDERTEST_DXIL names): one
        // thread stores 32 results, which are read back and printed with what D3D12 defines.
        if std::env::args().nth(1).as_deref() == Some("nan") {
            let folder = std::env::var_os("ORDERTEST_DXIL").expect("ORDERTEST_DXIL: the folder of nan.dxil");
            let code = std::fs::read(std::path::Path::new(&folder).join("nan.dxil")).expect("nan.dxil");
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 4 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: params.as_ptr(), ..Default::default() };
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("a root signature");
            let blob = blob.unwrap();
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .expect("the pipeline of nan.dxil");
            let results = buffer(&device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(&device, 256, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let (allocator, list) = gpu.list();
            list.Reset(&allocator, None).unwrap();
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            let constants = [0.0f32.to_bits(), 1.0f32.to_bits(), 0x7fc0_0000u32, 0];
            list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            list.SetComputeRootUnorderedAccessView(1, results.GetGPUVirtualAddress());
            list.Dispatch(1, 1, 1);
            list.ResourceBarrier(&[transition(&results, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyResource(&back, &results);
            list.Close().unwrap();
            gpu.run(&[&list]);
            gpu.idle();
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data)).unwrap();
            let words = std::slice::from_raw_parts(data.cast::<u32>(), 32);
            let what = [
                ("0/0", "NaN"), ("NaN from its bits", "NaN"), ("1/0", "inf"), ("log2(0)", "-inf"),
                ("max(NaN, 1)", "1"), ("max(1, NaN)", "1"), ("min(NaN, 1)", "1"), ("min(1, NaN)", "1"),
                ("saturate(NaN)", "0"), ("clamp(NaN, 0, 1)", "0"), ("max(NaN, 0)", "0"),
                ("NaN > 0 ? 1 : 2", "2"), ("NaN == NaN ? 1 : 2", "2"), ("NaN != NaN ? 1 : 2", "1"), ("isnan(NaN) ? 1 : 2", "1"),
                ("inf * 0", "NaN"), ("inf - inf", "NaN"), ("sqrt(-1)", "NaN"), ("pow(0, 0)", "1 or NaN"), ("exp2(log2(0))", "0"),
                ("log2(-1)", "NaN"), ("lerp(NaN, 1, 1)", "NaN"), ("saturate(inf)", "1"), ("saturate(-inf)", "0"), ("abs(NaN)", "NaN"),
                ("sin(inf)", "NaN"), ("1 / max(0, 0)", "inf"), ("smoothstep(0, 1, NaN)", "0 or NaN"),
                ("max(0/0, 1)", "1"), ("min(max(0/0, 0), 1)", "0"), ("isinf(inf) ? 1 : 2", "1"), ("(float)(int)NaN", "0"),
            ];
            for (n, (name, defined)) in what.iter().enumerate() {
                println!("{name:>24} = {:<12} {:#010x}   (D3D12: {defined})", f32::from_bits(words[n]), words[n]);
            }
            return;
        }

        // What the NGX core of this host says it has, and whether it makes a feature it does not
        // name. On a Mac the core is Apple's (`nvngx.dll`: D3DMetal's, which answers with MetalFX;
        // `tools/macos/larp.sh` offers it to Wine and sets D3DM_ENABLE_METALFX=1, and this mode
        // needs the same WINEDLLPATH). `ngx [feature]`: the capability map's entries by every
        // getter, then a feature made on a list of this device: 1 DLSS, 11 frame generation,
        // 13 ray reconstruction (all three unless one is named).
        if std::env::args().nth(1).as_deref() == Some("ngx") {
            use std::ffi::{CStr, c_void};
            use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
            use windows::core::w;
            type Params = *mut *const usize;
            #[repr(C)]
            struct CommonInfo {
                paths: *const *const u16,
                path_count: u32,
                internal: *mut c_void,
                log: Option<unsafe extern "C" fn(*const u8, u32, i32)>,
                log_level: u32,
                other_sinks_off: bool,
            }
            unsafe extern "C" fn said(message: *const u8, level: u32, feature: i32) {
                let text = unsafe { CStr::from_ptr(message.cast()) }.to_string_lossy();
                println!("  NGX says (level {level}, feature {feature}): {}", text.trim_end());
            }
            let module = LoadLibraryW(w!("nvngx.dll")).expect("nvngx.dll: the NGX core (on a Mac: WINEDLLPATH as tools/macos/larp.sh sets it, D3DM_ENABLE_METALFX=1)");
            let export = |name: PCSTR| GetProcAddress(module, name).unwrap_or_else(|| panic!("the core has no {}", name.to_string().unwrap())) as usize;
            let init: unsafe extern "C" fn(*const u8, i32, *const u8, *const u16, *mut c_void, u32, *const CommonInfo) -> u32 =
                std::mem::transmute(export(s!("NVSDK_NGX_D3D12_Init_ProjectID")));
            let capability: unsafe extern "C" fn(*mut Params) -> u32 = std::mem::transmute(export(s!("NVSDK_NGX_D3D12_GetCapabilityParameters")));
            let allocate: unsafe extern "C" fn(*mut Params) -> u32 = std::mem::transmute(export(s!("NVSDK_NGX_D3D12_AllocateParameters")));
            let destroy: unsafe extern "C" fn(Params) -> u32 = std::mem::transmute(export(s!("NVSDK_NGX_D3D12_DestroyParameters")));
            let create: unsafe extern "C" fn(*mut c_void, i32, Params, *mut *mut c_void) -> u32 = std::mem::transmute(export(s!("NVSDK_NGX_D3D12_CreateFeature")));
            let release: unsafe extern "C" fn(*mut c_void) -> u32 = std::mem::transmute(export(s!("NVSDK_NGX_D3D12_ReleaseFeature")));
            let info = CommonInfo { paths: std::ptr::null(), path_count: 0, internal: std::ptr::null_mut(), log: Some(said), log_level: 2, other_sinks_off: false };
            let data: Vec<u16> = std::env::temp_dir().to_string_lossy().encode_utf16().chain(Some(0)).collect();
            let result = init(c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10".as_ptr().cast(), 0, c"1.0".as_ptr().cast(), data.as_ptr(), device.as_raw(), 0x15, &info);
            println!("init: {result:#x} (1 is success)");
            // The map's virtual functions, with MSVC's order of overloads: Set for pointer, D3D12,
            // D3D11, i32, u32, f64, f32, u64 at 0..8, the same eight Get at 8..16.
            let slot = |map: Params, n: usize| *(*map).add(n);
            let get = |map: Params, n: usize, name: &CStr| -> Option<u64> {
                let f: unsafe extern "C" fn(Params, *const u8, *mut u64) -> u32 = std::mem::transmute(slot(map, n));
                let mut out = 0u64;
                (f(map, name.as_ptr().cast(), &mut out) == 1).then_some(out)
            };
            let set_u32 = |map: Params, name: &CStr, value: u32| {
                let f: unsafe extern "C" fn(Params, *const u8, u32) = std::mem::transmute(slot(map, 4));
                f(map, name.as_ptr().cast(), value);
            };
            let mut caps: Params = std::ptr::null_mut();
            let result = capability(&mut caps);
            println!("capability parameters: {result:#x}");
            if !caps.is_null() {
                let names = [
                    c"SuperSampling.Available", c"SuperSampling.FeatureInitResult", c"SuperSampling.NeedsUpdatedDriver", c"SuperSampling.MinDriverVersionMajor",
                    c"FrameGeneration.Available", c"FrameGeneration.FeatureInitResult", c"FrameGeneration.NeedsUpdatedDriver", c"FrameGeneration.MinDriverVersionMajor",
                    c"DLSSG.MustCallEval", c"DLSSG.BurstCaptureRunning", c"DLSSG.MultiFrameCountMax",
                    c"SuperSamplingDenoising.Available", c"SuperSamplingDenoising.FeatureInitResult", c"SuperSamplingDenoising.NeedsUpdatedDriver",
                    c"RayReconstruction.Available", c"DLSSMode", c"Sharpness", c"PerfQualityValue",
                ];
                for name in names {
                    let by: Vec<String> = [(11, "i32"), (12, "u32"), (14, "f32"), (15, "u64"), (13, "f64"), (8, "pointer")]
                        .into_iter()
                        .filter_map(|(n, kind)| get(caps, n, name).map(|v| format!("{kind} {v:#x}")))
                        .collect();
                    println!("  {:<42} {}", name.to_string_lossy(), if by.is_empty() { "not there".to_owned() } else { by.join(", ") });
                }
                destroy(caps);
            }
            let wanted: Option<i32> = std::env::args().nth(2).and_then(|v| v.parse().ok());
            for (feature, what) in [(1, "DLSS"), (11, "frame generation"), (13, "ray reconstruction")] {
                if wanted.is_some_and(|w| w != feature) {
                    continue;
                }
                let mut map: Params = std::ptr::null_mut();
                let result = allocate(&mut map);
                if result != 1 || map.is_null() {
                    println!("{what}: no parameter map ({result:#x})");
                    continue;
                }
                for (name, value) in [
                    (c"CreationNodeMask", 1), (c"VisibilityNodeMask", 1), (c"Width", if feature == 11 { 3840 } else { 1280 }), (c"Height", if feature == 11 { 2160 } else { 720 }),
                    (c"OutWidth", 3840), (c"OutHeight", 2160), (c"PerfQualityValue", 3), (c"DLSS.Feature.Create.Flags", 0x4b),
                    (c"DLSSG.BackbufferFormat", 28), (c"DLSSG.InternalWidth", 1280), (c"DLSSG.InternalHeight", 720), (c"DLSSG.DynamicResolution", 0),
                ] {
                    set_u32(map, name, value);
                }
                let (allocator, list) = gpu.list();
                list.Reset(&allocator, None).unwrap();
                let mut handle = std::ptr::null_mut();
                let result = create(list.as_raw(), feature, map, &mut handle);
                list.Close().unwrap();
                gpu.run(&[&list]);
                gpu.idle();
                println!("{what} (feature {feature}): made {result:#x}, handle {handle:p}");
                if !handle.is_null() {
                    println!("  released {:#x}", release(handle));
                }
                destroy(map);
            }
            return;
        }

        // Does a queue macOS has stopped listening to take the rest of the process with it?
        // `stopped [tries] [seconds]`: draws whose every pixel runs for seconds, which macOS ends
        // as hangs, each in a submission that ends with a mark (a copy of the submission's
        // number from upload memory to read-back memory), until the mark alone does not land
        // on that queue either. Then the mark on a second direct queue made before all of it,
        // on a queue made now, and a short draw on the new queue.
        if std::env::args().nth(1).as_deref() == Some("stopped") {
            let arg = |n: usize, or: u32| std::env::args().nth(n).and_then(|v| v.parse().ok()).unwrap_or(or);
            let (tries, seconds) = (arg(2, 64), arg(3, 4));
            const DRAW: &str = r#"
cbuffer C : register(b0) { uint passes; uint tag; };
float4 vs(uint id : SV_VertexID) : SV_Position { return float4(float2((id << 1) & 2, id & 2) * 2.0 - 1.0, 0.0, 1.0); }
float4 ps(float4 p : SV_Position) : SV_Target {
    uint v = (uint)p.x * 7919u + (uint)p.y + tag;
    for (uint i = 0; i < passes; i++) v = v * 1664525u + 1013904223u;
    return float4((v & 255u) / 255.0, 0.0, 0.0, 1.0);
}
"#;
            let blob = |entry: PCSTR, target: PCSTR| {
                let mut code = None;
                let mut errors = None;
                let done = D3DCompile(DRAW.as_ptr().cast(), DRAW.len(), s!("stopped"), None, None, entry, target, 0, 0, &mut code, Some(&mut errors));
                if let Err(e) = done {
                    let text = errors.map(|b: ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned());
                    panic!("the shader did not compile: {e} {text:?}");
                }
                code.unwrap()
            };
            let (vs, ps) = (blob(s!("vs"), s!("vs_5_1")), blob(s!("ps"), s!("ps_5_1")));
            let bytes = |b: &ID3DBlob| D3D12_SHADER_BYTECODE { pShaderBytecode: b.GetBufferPointer(), BytecodeLength: b.GetBufferSize() };
            let params = [D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            }];
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: params.as_ptr(), ..Default::default() };
            let mut signature: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut signature, None).expect("a root signature");
            let signature = signature.unwrap();
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, std::slice::from_raw_parts(signature.GetBufferPointer().cast::<u8>(), signature.GetBufferSize())).unwrap();
            let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: bytes(&vs),
                PS: bytes(&ps),
                SampleMask: u32::MAX,
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            desc.RTVFormats[0] = format;
            desc.BlendState.RenderTarget[0].RenderTargetWriteMask = 0xf;
            desc.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
            desc.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
            let pso: ID3D12PipelineState = device.CreateGraphicsPipelineState(&desc).expect("the draw's pipeline");
            let (width, height) = (512u32, 256u32);
            let texture = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(width),
                Height: height,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let mut target: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &texture,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    None,
                    &mut target,
                )
                .expect("a target");
            let target = target.unwrap();
            let views: ID3D12DescriptorHeap =
                device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() }).unwrap();
            let view = views.GetCPUDescriptorHandleForHeapStart();
            device.CreateRenderTargetView(&target, None, view);
            // The mark: a list that copies the number the CPU wrote last.
            let number = buffer(&device, 256, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let seen = buffer(&device, 256, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let mut number_at = std::ptr::null_mut();
            number.Map(0, None, Some(&mut number_at)).unwrap();
            let (_mark_allocator, mark) = gpu.list();
            mark.Reset(&_mark_allocator, None).unwrap();
            mark.CopyBufferRegion(&seen, 0, &number, 0, 8);
            mark.Close().unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut submitted = 0u64;
            // A submission on `queue`: the draw of `passes` (none: the mark alone), then the
            // mark. Whether the mark landed, how long the queue took, whether its fence came.
            let mut submit = |queue: &ID3D12CommandQueue, passes: Option<u32>| -> (bool, f64, bool) {
                submitted += 1;
                number_at.cast::<u64>().write_volatile(submitted);
                let mut lists: Vec<Option<ID3D12CommandList>> = Vec::new();
                let drawn = passes.map(|passes| {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    l.SetPipelineState(&pso);
                    l.SetGraphicsRootSignature(&root);
                    l.SetGraphicsRoot32BitConstants(0, 2, [passes, submitted as u32].as_ptr().cast(), 0);
                    l.OMSetRenderTargets(1, Some(&view), false, None);
                    l.RSSetViewports(&[D3D12_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, ..Default::default() }]);
                    l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 }]);
                    l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    l.DrawInstanced(3, 1, 0, 0);
                    l.Close().unwrap();
                    (allocator, l)
                });
                if let Some((_, l)) = &drawn {
                    lists.push(Some(l.cast().unwrap()));
                }
                lists.push(Some(mark.cast().unwrap()));
                let began = std::time::Instant::now();
                // One list a call, as the layer sends them on a Mac.
                for list in &lists {
                    queue.ExecuteCommandLists(std::slice::from_ref(list));
                }
                queue.Signal(&fence, submitted).unwrap();
                let mut came = true;
                while fence.GetCompletedValue() < submitted {
                    if began.elapsed().as_secs() >= 30 {
                        came = false;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
                let ms = began.elapsed().as_secs_f64() * 1e3;
                let mut at = std::ptr::null_mut();
                seen.Map(0, None, Some(&mut at)).unwrap();
                let landed = at.cast::<u64>().read_volatile() == submitted;
                seen.Unmap(0, None);
                (landed, ms, came)
            };
            let first = gpu.queue.clone();
            let second: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
            println!("the mark alone: first queue {:?}, second queue {:?}", submit(&first, None), submit(&second, None));
            // A first draw, not timed (the pipeline is compiled in it), then passes a
            // millisecond from a draw of 20 ms or more.
            submit(&first, Some(1));
            let mut n = 1024u32;
            let per_ms = loop {
                let (landed, ms, _) = submit(&first, Some(n));
                assert!(landed, "a short draw runs to its mark");
                if ms >= 20.0 {
                    break f64::from(n) / ms;
                }
                n *= 2;
            };
            let long = (per_ms * 1000.0 * f64::from(seconds)).min(f64::from(u32::MAX)) as u32;
            println!("{per_ms:.0} passes a millisecond over {width}x{height} pixels; the long draw makes {long}");
            let mut stopped = None;
            for attempt in 1..=tries {
                let (landed, ms, came) = submit(&first, Some(long));
                let alone = submit(&first, None);
                println!(
                    "long draw {attempt}: its mark {}, {ms:.0} ms, its fence {}; the mark alone after it: {}",
                    if landed { "landed" } else { "did not land" },
                    if came { "came" } else { "did not come in 30 s" },
                    if alone.0 { "landed" } else { "DID NOT LAND" },
                );
                if !alone.0 {
                    stopped = Some(attempt);
                    break;
                }
            }
            let Some(after) = stopped else {
                println!("the first queue ran the mark after each of {tries} long draws: not stopped");
                return;
            };
            println!("the first queue runs nothing after {after} long draws; the device says {:?}", device.GetDeviceRemovedReason());
            let say = |what: &str, (landed, ms, came): (bool, f64, bool)| {
                println!("{what}: the mark {}, {ms:.1} ms, the fence {}", if landed { "landed" } else { "DID NOT LAND" }, if came { "came" } else { "did not come" });
            };
            say("the first queue again", submit(&first, None));
            say("the second queue, made before", submit(&second, None));
            say("the second queue, a short draw", submit(&second, Some(n)));
            let third: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
            say("a third queue, made now", submit(&third, None));
            say("the third queue, a short draw", submit(&third, Some(n)));
            say("the first queue once more", submit(&first, None));
            // And the same again on the third: is every queue given the same patience?
            let mut again = None;
            for attempt in 1..=tries {
                let (landed, ms, _) = submit(&third, Some(long));
                let alone = submit(&third, None);
                println!("third queue, long draw {attempt}: its mark {}, {ms:.0} ms; the mark alone after it: {}", if landed { "landed" } else { "did not land" }, if alone.0 { "landed" } else { "DID NOT LAND" });
                if !alone.0 {
                    again = Some(attempt);
                    break;
                }
            }
            println!("the third queue stopped after {again:?} long draws");
            let fourth: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
            say("a fourth queue, made now", submit(&fourth, None));
            say("the second queue, made before", submit(&second, None));
            return;
        }

        if std::env::args().nth(1).as_deref() == Some("kill") {
            let arg = |n: usize, or: u32| std::env::args().nth(n).and_then(|v| v.parse().ok()).unwrap_or(or);
            let (seconds, loops, groups, per_list, barriers, others) = (arg(2, 10), arg(3, 1024), arg(4, 1), arg(5, 1), arg(6, 0), arg(7, 0));
            // (The program is `work.hlsl` beside the crate; D3DCompile refuses a thread-group
            // wait in varying flow control, X4026, so it gets the program without the two
            // lines of barriers 2 and 3, which then need `ORDERTEST_DXIL`.)
            const WORK: &str = include_str!("../work.hlsl");
            let dxil = std::env::var_os("ORDERTEST_DXIL").map(|dir| std::fs::read(std::path::Path::new(&dir).join("work.dxil")).expect("work.dxil"));
            if dxil.is_none() && barriers >= 2 {
                println!("barriers {barriers} need the program as DXIL (ORDERTEST_DXIL)");
                return;
            }
            let plain: String = WORK.lines().filter(|l| !l.contains("barriers == 2") && !l.contains("barriers == 3")).map(|l| format!("{l}\n")).collect::<String>().replace("} else if (barriers != 0) {", "if (barriers != 0) {");
            let dxil = std::sync::Arc::new(dxil);
            let plain = std::sync::Arc::new(plain);
            struct Own<T>(T);
            // SAFETY: D3D12 objects are free-threaded.
            unsafe impl<T> Send for Own<T> {}
            unsafe fn make(device: &ID3D12Device, dxil: &Option<Vec<u8>>, plain: &str) -> (ID3D12RootSignature, ID3D12PipelineState) { unsafe {
                let params = [
                    D3D12_ROOT_PARAMETER {
                        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                        Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 } },
                        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                    },
                    D3D12_ROOT_PARAMETER {
                        ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                        Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
                        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                    },
                ];
                let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: params.as_ptr(), ..Default::default() };
                let mut blob: Option<ID3DBlob> = None;
                D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("a root signature");
                let blob = blob.unwrap();
                let root: ID3D12RootSignature =
                    device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
                let mut code = None;
                let mut errors = None;
                if dxil.is_none() {
                    if let Err(e) = D3DCompile(plain.as_ptr().cast(), plain.len(), s!("work"), None, None, s!("work"), s!("cs_5_1"), 0, 0, &mut code, Some(&mut errors)) {
                        let text = errors.map(|b: ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned());
                        panic!("the shader did not compile: {e} {text:?}");
                    }
                }
                let code: Option<ID3DBlob> = code;
                let bytes: &[u8] = match (dxil, &code) {
                    (Some(d), _) => d.as_slice(),
                    (None, Some(c)) => std::slice::from_raw_parts(c.GetBufferPointer().cast::<u8>(), c.GetBufferSize()),
                    _ => unreachable!(),
                };
                let pso: ID3D12PipelineState = device
                    .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
                        ..Default::default()
                    })
                    .expect("a pipeline");
                (root, pso)
            } }
            let (root, pso) = make(&device, &dxil, &plain);
            let out = buffer(&device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(&device, 4096, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            // The other queues: each a thread that sends one small dispatch after another.
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let sent_by_others = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let mut threads = Vec::new();
            for _ in 0..others {
                let (device, stop, count) = (Own(device.clone()), stop.clone(), sent_by_others.clone());
                let (dxil, plain) = (dxil.clone(), plain.clone());
                threads.push(std::thread::spawn(move || {
                    let device = device;
                    let device = &device.0;
                    let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
                    let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                    let (root, pso) = make(device, &dxil, &plain);
                    let out = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                    let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
                    list.Close().unwrap();
                    let mut value = 0u64;
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        alloc.Reset().unwrap();
                        list.Reset(&alloc, None).unwrap();
                        list.SetComputeRootSignature(&root);
                        list.SetPipelineState(&pso);
                        let constants = [64u32, 0];
                        list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
                        list.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                        list.Dispatch(1, 1, 1);
                        list.Close().unwrap();
                        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                        value += 1;
                        queue.Signal(&fence, value).unwrap();
                        let began = std::time::Instant::now();
                        while fence.GetCompletedValue() < value && began.elapsed().as_secs() < 5 {
                            std::thread::yield_now();
                        }
                        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }));
            }
            let (alloc, list) = gpu.list();
            let began = std::time::Instant::now();
            let (mut sent, mut lists, mut slow, mut longest, mut total) = (0u64, 0u64, 0u64, 0f64, 0f64);
            while began.elapsed().as_secs() < u64::from(seconds) {
                alloc.Reset().unwrap();
                list.Reset(&alloc, None).unwrap();
                list.SetComputeRootSignature(&root);
                list.SetPipelineState(&pso);
                let constants = [loops, barriers];
                list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
                list.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                for _ in 0..per_list {
                    list.Dispatch(groups, 1, 1);
                }
                list.Close().unwrap();
                let at = std::time::Instant::now();
                gpu.run(&[&list]);
                gpu.idle();
                let took = at.elapsed().as_secs_f64() * 1e3;
                sent += u64::from(per_list);
                lists += 1;
                total += took;
                longest = longest.max(took);
                slow += u64::from(took > 90.0);
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            for t in threads {
                let _ = t.join();
            }
            alloc.Reset().unwrap();
            list.Reset(&alloc, None).unwrap();
            list.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyBufferRegion(&back, 0, &out, 0, 16);
            list.Close().unwrap();
            gpu.run(&[&list]);
            gpu.idle();
            let mut read = std::ptr::null_mut();
            back.Map(0, None, Some(&mut read)).unwrap();
            let finished = u64::from(*read.cast::<u32>());
            println!(
                "{} threads turning {loops} times{}, {groups} groups a dispatch, {per_list} dispatches a list, {others} other queues ({} lists of theirs): {lists} lists in {seconds} s, {:.2} ms a list (longest {longest:.1}, {slow} over 90 ms); dispatches sent {sent}, finished {finished}{}",
                64 * groups,
                match barriers {
                    0 => "",
                    1 => " with group barriers",
                    2 => " with group barriers a quarter of the group has left before",
                    _ => " with group barriers a quarter of the group branches around",
                },
                sent_by_others.load(std::sync::atomic::Ordering::Relaxed),
                total / lists.max(1) as f64,
                if finished == sent & 0xffff_ffff { "" } else { "  <-- NOT ALL FINISHED" },
            );
            return;
        }

        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: params.as_ptr(), ..Default::default() };
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("a root signature");
        let blob = blob.unwrap();
        let root: ID3D12RootSignature =
            device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
        let copy = compile(&device, &root, s!("copy"));
        let count = compile(&device, &root, s!("count"));
        let heavy = compile(&device, &root, s!("heavy"));
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let mut signature: Option<ID3D12CommandSignature> = None;
        device
            .CreateCommandSignature(
                &D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 },
                None::<&ID3D12RootSignature>,
                &mut signature,
            )
            .expect("a command signature");
        let signature = signature.unwrap();

        let upload = buffer(&device, 4096, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
        let record = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
        let scrap = buffer(&device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let out = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let back = buffer(&device, 4096, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        let mut written = std::ptr::null_mut();
        upload.Map(0, None, Some(&mut written)).unwrap();
        let written = written.cast::<u32>();
        let mut read = std::ptr::null_mut();
        back.Map(0, None, Some(&mut read)).unwrap();
        let read = read.cast::<u32>();

        // A small render target: a clear of it in list B puts a render pass ahead of B's reads.
        let target = {
            let props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 64,
                Height: 64,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let mut r: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut r).expect("a target");
            r.unwrap()
        };
        let views: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() })
            .unwrap();
        let view = views.GetCPUDescriptorHandleForHeapStart();
        device.CreateRenderTargetView(&target, None, view);
        let (alloc_a, a) = gpu.list();
        let (alloc_b, b) = gpu.list();
        let (alloc_c, c) = gpu.list();
        let b7: ID3D12GraphicsCommandList7 = b.cast().expect("enhanced barriers");
        let rounds: u32 = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(300);
        let heavy_groups: u32 = std::env::args().nth(2).and_then(|v| v.parse().ok()).unwrap_or(2048);
        println!("{rounds} rounds a case; list A's own dispatch before its copy: {heavy_groups} groups of 64 threads");
        println!("{:<22} {:<18} {:<14} {:<12} {:>10} {:>10}", "barrier in list B", "A and B submitted", "A ends with", "B reads behind", "stale word", "stale count");
        // The same through root views (a GPU address in the root arguments, no size): D3D12
        // promises nothing there; Windows drivers give zeros for address 0 and whatever lies
        // behind a buffer's end. `rootview <null|valid> <offset> <read|store>`.
        if std::env::args().nth(1).as_deref() == Some("rootview") {
            let arg = |n: usize| std::env::args().nth(n).unwrap_or_default();
            let null = arg(2) == "null";
            let offset: u32 = arg(3).parse().unwrap_or(0);
            let store = arg(4) == "store";
            const ROOTS: &str = r#"
cbuffer C : register(b0) { uint offset; uint unused; };
ByteAddressBuffer src : register(t0);
RWByteAddressBuffer dst : register(u0);
RWByteAddressBuffer result : register(u1);
[numthreads(1, 1, 1)] void probe(uint3 id : SV_DispatchThreadID) { uint v = src.Load(offset); result.Store(0, v); result.Store(4, 0x600Du); }
[numthreads(1, 1, 1)] void put(uint3 id : SV_DispatchThreadID) { dst.Store(offset, 0xBADu); result.Store(4, 0x600Du); }
"#;
            let view = |kind, register| D3D12_ROOT_PARAMETER {
                ParameterType: kind,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            };
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                view(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
                view(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
                view(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 4, pParameters: params.as_ptr(), ..Default::default() };
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("a root signature");
            let blob = blob.unwrap();
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
            // `ORDERTEST_DXIL=<folder>`: the same two programs as DXIL (probe.dxil, put.dxil).
            let dxil = std::env::var_os("ORDERTEST_DXIL").map(|dir| {
                std::fs::read(std::path::Path::new(&dir).join(if store { "put.dxil" } else { "probe.dxil" })).expect("the DXIL file")
            });
            let mut code = None;
            let mut errors = None;
            let entry = if store { s!("put") } else { s!("probe") };
            if dxil.is_none() {
                if let Err(e) = D3DCompile(ROOTS.as_ptr().cast(), ROOTS.len(), s!("roots"), None, None, entry, s!("cs_5_1"), 0, 0, &mut code, Some(&mut errors)) {
                    let text = errors.map(|b: ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned());
                    panic!("the shader did not compile: {e} {text:?}");
                }
            }
            let code: Option<ID3DBlob> = code;
            let bytes: &[u8] = match (&dxil, &code) {
                (Some(d), _) => d,
                (None, Some(c)) => std::slice::from_raw_parts(c.GetBufferPointer().cast::<u8>(), c.GetBufferSize()),
                _ => unreachable!(),
            };
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
                    ..Default::default()
                })
                .expect("a pipeline");
            print!("{}", if dxil.is_some() { "DXIL: " } else { "DXBC: " });
            let source = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let target = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let out = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(&device, 4096, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let (alloc, list) = gpu.list();
            alloc.Reset().unwrap();
            list.Reset(&alloc, None).unwrap();
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            let constants = [offset, 0];
            list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, if null && !store { 0 } else { source.GetGPUVirtualAddress() });
            list.SetComputeRootUnorderedAccessView(2, if null && store { 0 } else { target.GetGPUVirtualAddress() });
            list.SetComputeRootUnorderedAccessView(3, out.GetGPUVirtualAddress());
            list.Dispatch(1, 1, 1);
            list.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyBufferRegion(&back, 0, &out, 0, 16);
            list.Close().unwrap();
            gpu.run(&[&list]);
            gpu.idle();
            let mut read = std::ptr::null_mut();
            back.Map(0, None, Some(&mut read)).unwrap();
            let read = read.cast::<u32>();
            let (value, marker) = (*read, *read.add(1));
            println!(
                "{} through a root view {} at byte {offset}: {}",
                if store { "a store" } else { "a read" },
                if null { "at address 0" } else { "of a buffer of 4096 bytes" },
                if marker == 0x600D { format!("the program ran to its end (read {value:#x})") } else { "THE PROGRAM DID NOT FINISH".to_owned() },
            );
            return;
        }
        // What a read or a store through a null view, or past a view's end, does: D3D12 says a
        // read gives zeros and a store is dropped. `nulls <which> <offset> <read|store>`.
        // What does a ray query do with what a view slot can hold where the title expects a
        // structure, with geometry and instances as a title's unfilled data leaves them, and
        // with rays D3D12 leaves undefined? `rays <case> <ray> <seconds> <groups>`: lists of one
        // dispatch for some seconds, every thread asking one ray (`rays.hlsl` has the kinds) of
        // the structure in slot 0 of the heap, which holds:
        //   valid     a top level of one instance of one triangle (every ray hits)
        //   empty     a top level of no instances
        //   null      a null structure view (D3D12: every ray misses)
        //   masked    a top level whose one instance has mask 0 and no bottom level (the
        //             layer's instance of a bottom level it has no host structure for)
        //   nullblas  the same instance with mask 0xFF
        //   buffer    a raw view of a zeroed buffer, garbage: of a buffer of 0xA5 bytes (what
        //             a slot read from title memory can hold; D3D12 leaves both undefined)
        //   stale     a view of a top level whose buffer was released after the view was made
        //   wild-bottom, inside-bottom, buffer-bottom, gone-bottom
        //             a top level built over an instance whose bottom level is an address
        //             nothing lies at, one inside the bottom level, a buffer's that is no
        //             structure, or that of the bottom level released before (D3D12: undefined)
        //   written, written-unordered, written-wild, written-gone, written-null
        //             every list writes the instance on the card (a pass of its own), builds
        //             the top level over it and asks its rays: the valid bottom level; the
        //             same with nothing between the pass and the build; by turns the valid one
        //             and an address nothing lies at, a released bottom level's, none
        //   released-bottom   the valid one, its bottom level's buffer released after the top
        //             level was built over it (D3D12: undefined)
        //   rebuilt-bottom    the valid one, its bottom level built again where it lies, the
        //             top level not
        //   churn-bottom, churn-both, churn-both-barriers
        //             the valid one, and every list builds the bottom level again where it
        //             lies, then (both) the top level, ahead of its rays; with a UAV barrier
        //             behind each build (barriers)
        //   nan-vertices, all-nan-vertices, inf-vertices, huge-vertices, noise-vertices
        //             the valid one with a third of its 1,024 triangles so (D3D12: a triangle
        //             whose first x is not a number is inactive)
        //   nan-transform, zero-transform, inf-transform, huge-transform
        //             the valid one with its instance placed so
        if std::env::args().nth(1).as_deref() == Some("rays") {
            use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_UNKNOWN};
            let arg = |n: usize| std::env::args().nth(n).unwrap_or_default();
            let case = arg(2);
            let ray = arg(3);
            let kind: u32 = ["plain", "nan-origin", "inf-origin", "zero-direction", "tmin-over-tmax", "negative-tmin", "huge", "nan-direction", "inf-tmax", "nan-t", "mixed"]
                .iter()
                .position(|k| *k == ray)
                .expect("a ray: plain, nan-origin, inf-origin, zero-direction, tmin-over-tmax, negative-tmin, huge, nan-direction, inf-tmax, nan-t, mixed") as u32;
            let seconds: u64 = arg(4).parse().unwrap_or(3);
            let groups: u32 = arg(5).parse().unwrap_or(64);
            let folder = std::env::var_os("ORDERTEST_DXIL").expect("ORDERTEST_DXIL: the folder of rays.dxil");
            let dxil = std::fs::read(std::path::Path::new(&folder).join("rays.dxil")).expect("rays.dxil");
            let device5: ID3D12Device5 = device.cast().expect("ID3D12Device5");
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
            let _ = device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, std::ptr::from_mut(&mut options).cast(), size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS5>() as u32);
            if options.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_1.0 {
                println!("no ray queries on this device (tier {}): D3DM_SUPPORT_DXR=1?", options.RaytracingTier.0);
                return;
            }
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 8 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 1, RegisterSpace: 0 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: 3,
                pParameters: params.as_ptr(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
                ..Default::default()
            };
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("a root signature");
            let blob = blob.unwrap();
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: dxil.as_ptr().cast(), BytecodeLength: dxil.len() },
                    ..Default::default()
                })
                .expect("a pipeline");
            // (the pass that writes an instance description on the card, for the written cases)
            let written = case.starts_with("written");
            let writer: Option<ID3D12PipelineState> = written.then(|| {
                let dxil = std::fs::read(std::path::Path::new(&folder).join("instances.dxil")).expect("instances.dxil");
                device
                    .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: dxil.as_ptr().cast(), BytecodeLength: dxil.len() },
                        ..Default::default()
                    })
                    .expect("a pipeline")
            });
            let upload = |bytes: &[u8]| {
                let b = buffer(&device, bytes.len().max(64) as u64, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut at = std::ptr::null_mut();
                b.Map(0, None, Some(&mut at)).unwrap();
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast::<u8>(), bytes.len());
                b.Unmap(0, None);
                b
            };
            // A structure of `inputs`, built now.
            let mut build = |inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS, gpu: &mut Gpu| {
                let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
                device5.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut info);
                let structure = buffer(&device, info.ResultDataMaxSizeInBytes.max(256), D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
                let scratch = buffer(&device, info.ScratchDataSizeInBytes.max(256), D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                let (alloc, list) = gpu.list();
                alloc.Reset().unwrap();
                list.Reset(&alloc, None).unwrap();
                let l4: ID3D12GraphicsCommandList4 = list.cast().expect("ID3D12GraphicsCommandList4");
                l4.BuildRaytracingAccelerationStructure(
                    &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                        DestAccelerationStructureData: structure.GetGPUVirtualAddress(),
                        Inputs: *inputs,
                        SourceAccelerationStructureData: 0,
                        ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
                    },
                    None,
                );
                list.Close().unwrap();
                gpu.run(&[&list]);
                gpu.idle();
                (structure, scratch, info.ResultDataMaxSizeInBytes)
            };
            // 1,024 triangles one behind another (the first is the one a plain ray hits); by the
            // case, a third of them hold what a title's unfilled or deactivated geometry holds.
            const TRIANGLES: usize = 1024;
            let mut corners: Vec<f32> = Vec::with_capacity(TRIANGLES * 9);
            let mut noise = 0x2545_F491u32;
            for t in 0..TRIANGLES {
                let z = t as f32 * 0.001;
                let mut triangle = [0.0, 0.0, z, 1.0, 0.0, z, 0.0, 1.0, z];
                if t % 3 == 1 {
                    match case.as_str() {
                        "nan-vertices" => triangle[0] = f32::NAN,
                        "all-nan-vertices" => triangle = [f32::NAN; 9],
                        "huge-vertices" => triangle = [3e38, -3e38, 3e38, -3e38, 3e38, -3e38, 3e38, 3e38, -3e38],
                        "inf-vertices" => triangle = [f32::INFINITY, 0.0, z, 1.0, f32::NEG_INFINITY, z, 0.0, 1.0, f32::INFINITY],
                        "noise-vertices" => {
                            for v in &mut triangle {
                                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                                *v = f32::from_bits(noise);
                            }
                        }
                        _ => {}
                    }
                }
                corners.extend(triangle);
            }
            let vertices = upload(std::slice::from_raw_parts(corners.as_ptr().cast::<u8>(), corners.len() * 4));
            let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
                Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                // ORDERTEST_NONOPAQUE=1: every triangle a ray crosses is a candidate the program
                // is asked about (a title's alpha-tested geometry), 1,024 of them for a plain ray.
                Flags: if std::env::var_os("ORDERTEST_NONOPAQUE").is_some() { D3D12_RAYTRACING_GEOMETRY_FLAG_NONE } else { D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE },
                Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                    Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                        Transform3x4: 0,
                        IndexFormat: DXGI_FORMAT_UNKNOWN,
                        VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                        IndexCount: 0,
                        VertexCount: (TRIANGLES * 3) as u32,
                        IndexBuffer: 0,
                        VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: vertices.GetGPUVirtualAddress(), StrideInBytes: 12 },
                    },
                },
            };
            // ORDERTEST_REFIT=<nan|inf|huge|noise|point>: the bottom level is built to be updated,
            // and every list updates it in place ahead of its rays (a title's skinned geometry),
            // by turns over the corners it was built with and over corners a third of whose
            // triangles hold that; ORDERTEST_REFIT_TOP=1 builds the top level again behind it.
            let refit = std::env::var("ORDERTEST_REFIT").ok().filter(|k| !k.is_empty());
            let refit_top = std::env::var_os("ORDERTEST_REFIT_TOP").is_some();
            let bottom_inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
                Flags: if refit.is_some() { D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE } else { D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_NONE },
                NumDescs: 1,
                DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
                Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: &geometry },
            };
            let (bottom, bottom_scratch, bottom_bytes) = build(&bottom_inputs, &mut gpu);
            // The one instance: at the origin; its mask and bottom level by the case.
            let (mask, below) = match case.as_str() {
                "masked" => (0u32, 0u64),
                "nullblas" => (0xFF, 0),
                // An instance whose bottom level is no structure's start: an address nothing
                // lies at, one inside the bottom level, one of a buffer that is no structure.
                "wild-bottom" => (0xFF, 0x23b_e6d3_4840),
                "inside-bottom" => (0xFF, bottom.GetGPUVirtualAddress() + 0x1000),
                "buffer-bottom" => (0xFF, vertices.GetGPUVirtualAddress()),
                _ => (0xFF, bottom.GetGPUVirtualAddress()),
            };
            // (gone-bottom: the bottom level's buffer is released before the top level is
            // built over its address)
            let bottom_at = bottom.GetGPUVirtualAddress();
            let mut bottom = Some(bottom);
            if case == "gone-bottom" {
                bottom = None;
            }
            let mut instance = [0u8; 64];
            let placed = match case.as_str() {
                "nan-transform" => [f32::NAN; 12],
                "zero-transform" => [0.0; 12],
                "inf-transform" => [f32::INFINITY; 12],
                "huge-transform" => [3e38; 12],
                _ => [1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            };
            for (i, v) in placed.iter().enumerate() {
                instance[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
            instance[48..52].copy_from_slice(&(mask << 24).to_le_bytes());
            instance[56..64].copy_from_slice(&below.to_le_bytes());
            let instances = upload(&instance);
            let top_inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
                NumDescs: u32::from(case != "empty"),
                DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
                Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: instances.GetGPUVirtualAddress() },
                ..Default::default()
            };
            let (top, top_scratch, top_bytes) = build(&top_inputs, &mut gpu);
            // The bottom level after the top level was built over it: released, or built again
            // where it lies (the top level is not built again, and still names its address).
            let again = |list: &ID3D12GraphicsCommandList, inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS, to: &ID3D12Resource, scratch: &ID3D12Resource| {
                let l4: ID3D12GraphicsCommandList4 = list.cast().expect("ID3D12GraphicsCommandList4");
                l4.BuildRaytracingAccelerationStructure(
                    &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                        DestAccelerationStructureData: to.GetGPUVirtualAddress(),
                        Inputs: *inputs,
                        SourceAccelerationStructureData: 0,
                        ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
                    },
                    None,
                );
            };
            let uav_barrier = || D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 { UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: ManuallyDrop::new(None) }) },
            };
            match case.as_str() {
                "released-bottom" => bottom = None,
                "rebuilt-bottom" => {
                    let (alloc, list) = gpu.list();
                    alloc.Reset().unwrap();
                    list.Reset(&alloc, None).unwrap();
                    again(&list, &bottom_inputs, bottom.as_ref().unwrap(), &bottom_scratch);
                    list.Close().unwrap();
                    gpu.run(&[&list]);
                    gpu.idle();
                }
                _ => {}
            }
            // The written cases: every list writes the instance on the card, builds the top
            // level over what it wrote, and asks its rays. The bottom level it writes is the
            // valid one, or by turns the valid one and: an address nothing lies at (written-wild),
            // that of a bottom level built and released (written-gone), none (written-null).
            let written_into = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let other_below: u64 = match case.as_str() {
                "written-wild" => 0x23b_e6d3_4840,
                "written-gone" => {
                    let (gone, _, _) = build(&bottom_inputs, &mut gpu);
                    gone.GetGPUVirtualAddress()
                }
                "written-null" => 0,
                _ => bottom_at,
            };
            let written_inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
                NumDescs: 1,
                DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
                Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: written_into.GetGPUVirtualAddress() },
                ..Default::default()
            };
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 4,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    ..Default::default()
                })
                .unwrap();
            let slot = heap.GetCPUDescriptorHandleForHeapStart();
            let structure_view = |at: u64| D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_UNKNOWN,
                ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
                Shader4ComponentMapping: 0x1688,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV { Location: at } },
            };
            let mut kept: Vec<ID3D12Resource> = Vec::new();
            let mut top = Some(top);
            match case.as_str() {
                "null" => device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&structure_view(0)), slot),
                "buffer" | "garbage" => {
                    let bytes = vec![if case == "garbage" { 0xA5u8 } else { 0 }; 4096];
                    let source = upload(&bytes);
                    let raw = D3D12_SHADER_RESOURCE_VIEW_DESC {
                        Format: DXGI_FORMAT_R32_TYPELESS,
                        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                        Shader4ComponentMapping: 0x1688,
                        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                            Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: 1024, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW },
                        },
                    };
                    device.CreateShaderResourceView(&source, Some(&raw), slot);
                    kept.push(source);
                }
                _ => {
                    device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&structure_view(top.as_ref().unwrap().GetGPUVirtualAddress())), slot);
                    if case == "stale" {
                        top = None;
                    }
                }
            }
            let out = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(&device, 4096, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let (alloc, list) = gpu.list();
            let began = std::time::Instant::now();
            let (mut lists, mut longest) = (0u64, 0.0f64);
            while began.elapsed().as_secs() < seconds {
                alloc.Reset().unwrap();
                list.Reset(&alloc, None).unwrap();
                // The builds of a frame ahead of its rays, in the same list: the bottom level
                // where it lies (churn-bottom: the top level stays as first built), then the
                // top level where it lies (churn-both), with a UAV barrier behind each build
                // (churn-both-barriers), as D3D12 asks between a build and what reads it.
                if let (Some(kind), Some(bottom)) = (&refit, &bottom) {
                    let mut at = std::ptr::null_mut();
                    vertices.Map(0, None, Some(&mut at)).unwrap();
                    let at = at.cast::<f32>();
                    let wild = lists % 2 == 0;
                    let mut noise = 0x2545_F491u32 ^ lists as u32;
                    for (i, good) in corners.iter().enumerate() {
                        let value = if !wild || (i / 9) % 3 != 1 {
                            *good
                        } else {
                            match kind.as_str() {
                                "nan" => f32::NAN,
                                "inf" => if i % 2 == 0 { f32::INFINITY } else { f32::NEG_INFINITY },
                                "huge" => if i % 2 == 0 { 3e38 } else { -3e38 },
                                "noise" => {
                                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                                    f32::from_bits(noise)
                                }
                                "point" => 0.5,
                                other => panic!("ORDERTEST_REFIT: nan, inf, huge, noise or point, not {other}"),
                            }
                        };
                        *at.add(i) = value;
                    }
                    vertices.Unmap(0, None);
                    let mut inputs = bottom_inputs;
                    inputs.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE | D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PERFORM_UPDATE;
                    let l4: ID3D12GraphicsCommandList4 = list.cast().expect("ID3D12GraphicsCommandList4");
                    l4.BuildRaytracingAccelerationStructure(
                        &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                            DestAccelerationStructureData: bottom.GetGPUVirtualAddress(),
                            Inputs: inputs,
                            SourceAccelerationStructureData: bottom.GetGPUVirtualAddress(),
                            ScratchAccelerationStructureData: bottom_scratch.GetGPUVirtualAddress(),
                        },
                        None,
                    );
                    list.ResourceBarrier(&[uav_barrier()]);
                    if refit_top {
                        again(&list, &top_inputs, top.as_ref().unwrap(), &top_scratch);
                        list.ResourceBarrier(&[uav_barrier()]);
                    }
                }
                if case.starts_with("churn") {
                    if let Some(bottom) = &bottom {
                        again(&list, &bottom_inputs, bottom, &bottom_scratch);
                    }
                    if case == "churn-both-barriers" {
                        list.ResourceBarrier(&[uav_barrier()]);
                    }
                    if case != "churn-bottom" {
                        again(&list, &top_inputs, top.as_ref().unwrap(), &top_scratch);
                        if case == "churn-both-barriers" {
                            list.ResourceBarrier(&[uav_barrier()]);
                        }
                    }
                }
                list.SetDescriptorHeaps(&[Some(heap.clone())]);
                list.SetComputeRootSignature(&root);
                let below = if lists % 2 == 1 { other_below } else { bottom_at };
                // ORDERTEST_MOST: the passes of its candidate loop a ray may make (8, as the cases
                // of 7.1 were run; a title's loop has no such end). ORDERTEST_RAYFLAGS: the ray's flags.
                let most: u32 = std::env::var("ORDERTEST_MOST").ok().and_then(|m| m.parse().ok()).unwrap_or(8);
                let flags: u32 = std::env::var("ORDERTEST_RAYFLAGS").ok().and_then(|m| m.parse().ok()).unwrap_or(0);
                // ORDERTEST_COMMIT=<n>: the loop commits its nth candidate; ORDERTEST_ABORT=1: and
                // ends the query there (`Abort`), then asks it to go on once more, as a loop does.
                let commit: u32 = std::env::var("ORDERTEST_COMMIT").ok().and_then(|m| m.parse().ok()).unwrap_or(0);
                let abort = u32::from(std::env::var_os("ORDERTEST_ABORT").is_some());
                let constants = [0u32, kind | flags << 8, f32::NAN.to_bits(), f32::INFINITY.to_bits(), below as u32, (below >> 32) as u32, 0xFF | (commit & 0xFFFF) << 8 | abort << 24, most];
                list.SetComputeRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
                list.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                list.SetComputeRootUnorderedAccessView(2, written_into.GetGPUVirtualAddress());
                if let Some(writer) = &writer {
                    list.SetPipelineState(writer);
                    list.Dispatch(1, 1, 1);
                    // (written-unordered: nothing between the pass and the build that reads it)
                    let ordered = case != "written-unordered";
                    if ordered {
                        list.ResourceBarrier(&[transition(&written_into, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)]);
                    }
                    again(&list, &written_inputs, top.as_ref().unwrap(), &top_scratch);
                    if ordered {
                        list.ResourceBarrier(&[
                            transition(&written_into, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
                            uav_barrier(),
                        ]);
                    }
                }
                list.SetPipelineState(&pso);
                list.Dispatch(groups, 1, 1);
                list.Close().unwrap();
                let sent = std::time::Instant::now();
                gpu.run(&[&list]);
                gpu.idle();
                longest = longest.max(sent.elapsed().as_secs_f64() * 1000.0);
                lists += 1;
            }
            alloc.Reset().unwrap();
            list.Reset(&alloc, None).unwrap();
            list.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyBufferRegion(&back, 0, &out, 0, 16);
            list.Close().unwrap();
            gpu.run(&[&list]);
            gpu.idle();
            let mut read = std::ptr::null_mut();
            back.Map(0, None, Some(&mut read)).unwrap();
            let read = read.cast::<u32>();
            let (missed, hit) = (u64::from(*read), u64::from(*read.add(1)));
            let (longest_loop, ended) = (*read.add(2), *read.add(3));
            let rays = lists * u64::from(groups) * 64;
            println!(
                "{ray} rays at {case} (bottom level {bottom_bytes} bytes, top level {top_bytes}): {lists} lists of {groups} groups in {seconds} s, longest {longest:.1} ms; \
                 {rays} rays asked, {hit} hit, {missed} missed{}; the longest candidate loop {longest_loop} passes, {ended} rays ended by the loop's own end",
                if hit + missed == rays % (1 << 32) || hit + missed == rays { "" } else { ": NOT EVERY RAY ANSWERED" },
            );
            drop((top, kept, bottom, instances, vertices, bottom_scratch, top_scratch));
            return;
        }
        // `texload <x> <y> <level>`: a texture's Load at a place past its edges, or at a level it
        // does not have (64x64, one level). D3D12 gives zeros there; Metal leaves it undefined.
        if std::env::args().nth(1).as_deref() == Some("texload") {
            let arg = |n: usize| std::env::args().nth(n).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
            let (x, y, level) = (arg(2), arg(3), arg(4));
            const TEXLOAD: &str = r#"
cbuffer C : register(b0) { int x; int y; int level; uint unused; };
Texture2D<float4> src : register(t0);
RWByteAddressBuffer result : register(u0);
[numthreads(1, 1, 1)] void probe(uint3 id : SV_DispatchThreadID) { float4 v = src.Load(int3(x, y, level)); result.Store(0, asuint(v.x)); result.Store(4, 0x600Du); }
"#;
            let ranges = [
                D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV, NumDescriptors: 1, BaseShaderRegister: 0, RegisterSpace: 0, OffsetInDescriptorsFromTableStart: 0 },
                D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV, NumDescriptors: 1, BaseShaderRegister: 0, RegisterSpace: 0, OffsetInDescriptorsFromTableStart: 1 },
            ];
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 4 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: params.as_ptr(), ..Default::default() };
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("a root signature");
            let blob = blob.unwrap();
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
            let mut code = None;
            let mut errors = None;
            if let Err(e) = D3DCompile(TEXLOAD.as_ptr().cast(), TEXLOAD.len(), s!("texload"), None, None, s!("probe"), s!("cs_5_1"), 0, 0, &mut code, Some(&mut errors)) {
                let text = errors.map(|b: ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned());
                panic!("the shader did not compile: {e} {text:?}");
            }
            let code: ID3DBlob = code.unwrap();
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.GetBufferPointer(), BytecodeLength: code.GetBufferSize() },
                    ..Default::default()
                })
                .expect("a pipeline");
            let texture = {
                let props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: 64,
                    Height: 64,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_FLOAT,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                };
                let mut r: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, None, &mut r).expect("a texture");
                r.unwrap()
            };
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 2,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    ..Default::default()
                })
                .unwrap();
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let at = |n: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + n * step };
            device.CreateShaderResourceView(&texture, None, at(0));
            let out = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(&device, 4096, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            device.CreateUnorderedAccessView(
                &out,
                None::<&ID3D12Resource>,
                Some(&D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV { FirstElement: 0, NumElements: 1024, StructureByteStride: 0, CounterOffsetInBytes: 0, Flags: D3D12_BUFFER_UAV_FLAG_RAW },
                    },
                }),
                at(1),
            );
            let (alloc, list) = gpu.list();
            alloc.Reset().unwrap();
            list.Reset(&alloc, None).unwrap();
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            let constants = [x, y, level, 0];
            list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, heap.GetGPUDescriptorHandleForHeapStart());
            list.Dispatch(1, 1, 1);
            list.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyBufferRegion(&back, 0, &out, 0, 16);
            list.Close().unwrap();
            gpu.run(&[&list]);
            gpu.idle();
            let mut read = std::ptr::null_mut();
            back.Map(0, None, Some(&mut read)).unwrap();
            let read = read.cast::<u32>();
            let (value, marker) = (*read, *read.add(1));
            println!(
                "a texture of 64x64 and one level, loaded at ({x}, {y}) of level {level}: {}",
                if marker == 0x600D { format!("the program ran to its end (read {value:#x})") } else { "THE PROGRAM DID NOT FINISH".to_owned() },
            );
            return;
        }
        if std::env::args().nth(1).as_deref() == Some("nulls") {
            let arg = |n: usize| std::env::args().nth(n).unwrap_or_default();
            let which: u32 = arg(2).parse().unwrap_or(0);
            let offset: u32 = arg(3).parse().unwrap_or(0);
            let store = arg(4) == "store";
            // ORDERTEST_TYPED=1: the views are typed ones (`Buffer<float4>`, 256 elements of
            // 16 bytes) and the offset is an element's index: a title's typed loads and stores at an
            // index it computes, which the translation bounds by D3D12's largest view alone.
            let typed = std::env::var_os("ORDERTEST_TYPED").is_some();
            const TYPED: &str = r#"
cbuffer C : register(b0) { uint offset; uint which; };
Buffer<float4> srcs[2] : register(t0);
RWBuffer<float4> dsts[2] : register(u0);
[numthreads(1, 1, 1)] void probe(uint3 id : SV_DispatchThreadID) { float v = srcs[which].Load(offset).x; dsts[1][0] = float4(v == 0.0 ? 1.0 : 2.0, 3.0, 0.0, 0.0); }
[numthreads(1, 1, 1)] void put(uint3 id : SV_DispatchThreadID) { dsts[which][offset] = float4(1.0, 2.0, 3.0, 4.0); dsts[1][0] = float4(1.0, 3.0, 0.0, 0.0); }
"#;
            const NULLS: &str = r#"
cbuffer C : register(b0) { uint offset; uint which; };
ByteAddressBuffer srcs[2] : register(t0);
RWByteAddressBuffer dsts[2] : register(u0);
[numthreads(1, 1, 1)] void probe(uint3 id : SV_DispatchThreadID) { uint v = srcs[which].Load(offset); dsts[1].Store(0, v); dsts[1].Store(4, 0x600Du); }
[numthreads(1, 1, 1)] void put(uint3 id : SV_DispatchThreadID) { dsts[which].Store(offset, 0xBADu); dsts[1].Store(4, 0x600Du); }
"#;
            let ranges = [
                D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV, NumDescriptors: 2, BaseShaderRegister: 0, RegisterSpace: 0, OffsetInDescriptorsFromTableStart: 0 },
                D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV, NumDescriptors: 2, BaseShaderRegister: 0, RegisterSpace: 0, OffsetInDescriptorsFromTableStart: 2 },
            ];
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: params.as_ptr(), ..Default::default() };
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("a root signature");
            let blob = blob.unwrap();
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap();
            let mut code = None;
            let mut errors = None;
            let entry = if store { s!("put") } else { s!("probe") };
            let source_text = if typed { TYPED } else { NULLS };
            if let Err(e) = D3DCompile(source_text.as_ptr().cast(), source_text.len(), s!("nulls"), None, None, entry, s!("cs_5_1"), 0, 0, &mut code, Some(&mut errors)) {
                let text = errors.map(|b: ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned());
                panic!("the shader did not compile: {e} {text:?}");
            }
            let code: ID3DBlob = code.unwrap();
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.GetBufferPointer(), BytecodeLength: code.GetBufferSize() },
                    ..Default::default()
                })
                .expect("a pipeline");
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 4,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    ..Default::default()
                })
                .unwrap();
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let at = |n: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + n * step };
            let srv = |elements: u32| D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: if typed { windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32G32B32A32_FLOAT } else { windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_TYPELESS },
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: 0x1688,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: 0,
                        NumElements: if typed { elements / 4 } else { elements },
                        StructureByteStride: 0,
                        Flags: if typed { D3D12_BUFFER_SRV_FLAG_NONE } else { D3D12_BUFFER_SRV_FLAG_RAW },
                    },
                },
            };
            let uav = |elements: u32| D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: if typed { windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32G32B32A32_FLOAT } else { windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_TYPELESS },
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: 0,
                        NumElements: if typed { elements / 4 } else { elements },
                        StructureByteStride: 0,
                        CounterOffsetInBytes: 0,
                        Flags: if typed { D3D12_BUFFER_UAV_FLAG_NONE } else { D3D12_BUFFER_UAV_FLAG_RAW },
                    },
                },
            };
            let source = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let target = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let out = buffer(&device, 4096, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(&device, 4096, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            device.CreateShaderResourceView(&source, Some(&srv(1024)), at(0));
            device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&srv(0)), at(1));
            // Stores: view 0 a buffer of its own, view 1 the result's (the null one takes its place when asked).
            if store && which == 1 {
                device.CreateUnorderedAccessView(None::<&ID3D12Resource>, None::<&ID3D12Resource>, Some(&uav(0)), at(2));
            } else {
                device.CreateUnorderedAccessView(&target, None::<&ID3D12Resource>, Some(&uav(1024)), at(2));
            }
            device.CreateUnorderedAccessView(&out, None::<&ID3D12Resource>, Some(&uav(1024)), at(3));
            let (alloc, list) = gpu.list();
            alloc.Reset().unwrap();
            list.Reset(&alloc, None).unwrap();
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            // A store through the null view is asked of view 0 (the null one sits there then).
            let index = if store { 0 } else { which };
            let constants = [offset, index];
            list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, heap.GetGPUDescriptorHandleForHeapStart());
            list.Dispatch(1, 1, 1);
            list.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyBufferRegion(&back, 0, &out, 0, 16);
            list.Close().unwrap();
            gpu.run(&[&list]);
            gpu.idle();
            let mut read = std::ptr::null_mut();
            back.Map(0, None, Some(&mut read)).unwrap();
            let read = read.cast::<u32>();
            let (value, marker) = (*read, *read.add(1));
            println!(
                "{}{} through {} at {} {offset}: {}",
                if typed { "typed: " } else { "" },
                if store { "a store" } else { "a read" },
                if (store && which == 1) || (!store && which == 1) { "a null view" } else { "a view of 4096 bytes" },
                if typed { "element" } else { "byte" },
                // (typed: the marker is the float 3.0, and the value 1.0 for a zero read, 2.0 for another)
                if marker == 0x600D || (typed && marker == 3.0f32.to_bits()) { format!("the program ran to its end (read {value:#x})") } else { "THE PROGRAM DID NOT FINISH".to_owned() },
            );
            return;
        }
        // Across queues: list A on another queue, its fence signalled behind it, and this
        // queue told to wait for that value before list B (`ID3D12CommandQueue::Wait`).
        if std::env::args().nth(3).as_deref() == Some("queues") {
            let other: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
            let copies: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() }).unwrap();
            let other_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let copy_alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
            let copy_list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &copy_alloc, None).unwrap();
            copy_list.Close().unwrap();
            let big = [
                buffer(&device, 64 << 20, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON),
                buffer(&device, 64 << 20, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON),
            ];
            let mut sent = 0u64;
            println!("{:<34} {:<22} {:>10} {:>10}", "list A runs on", "this queue waits", "stale word", "stale count");
            for (on_copy, waits) in [(false, false), (false, true), (true, false), (true, true)] {
                let (mut stale_word, mut stale_count, mut counted) = (0u32, 0u32, 0u32);
                for round in 0..rounds {
                    let groups = 1 + round % 61;
                    *written = groups;
                    *written.add(1) = 1;
                    *written.add(2) = 1;
                    if on_copy {
                        copy_alloc.Reset().unwrap();
                        copy_list.Reset(&copy_alloc, None).unwrap();
                        // Its own copies first, so that the record's comes late.
                        for _ in 0..4 {
                            copy_list.CopyBufferRegion(&big[1], 0, &big[0], 0, 64 << 20);
                        }
                        copy_list.CopyBufferRegion(&record, 0, &upload, 0, 12);
                        copy_list.Close().unwrap();
                        copies.ExecuteCommandLists(&[Some(copy_list.cast().unwrap())]);
                        sent += 1;
                        copies.Signal(&other_fence, sent).unwrap();
                    } else {
                        alloc_a.Reset().unwrap();
                        a.Reset(&alloc_a, None).unwrap();
                        a.SetComputeRootSignature(&root);
                        a.SetPipelineState(&heavy);
                        a.SetComputeRootShaderResourceView(0, record.GetGPUVirtualAddress() + 2048);
                        a.SetComputeRootUnorderedAccessView(1, scrap.GetGPUVirtualAddress());
                        a.Dispatch(heavy_groups.max(1), 1, 1);
                        a.CopyBufferRegion(&record, 0, &upload, 0, 12);
                        a.Close().unwrap();
                        other.ExecuteCommandLists(&[Some(a.cast().unwrap())]);
                        sent += 1;
                        other.Signal(&other_fence, sent).unwrap();
                    }
                    alloc_b.Reset().unwrap();
                    b.Reset(&alloc_b, None).unwrap();
                    b.SetComputeRootSignature(&root);
                    b.SetComputeRootShaderResourceView(0, record.GetGPUVirtualAddress());
                    b.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                    b.SetPipelineState(&copy);
                    b.Dispatch(1, 1, 1);
                    b.SetPipelineState(&count);
                    b.ExecuteIndirect(&signature, 1, &record, 0, None, 0);
                    b.Close().unwrap();
                    if waits {
                        gpu.queue.Wait(&other_fence, sent).unwrap();
                    }
                    gpu.run(&[&b]);
                    gpu.idle();
                    // The other queue idle too, before the result is read and the next round.
                    while other_fence.GetCompletedValue() < sent {
                        std::thread::yield_now();
                    }
                    alloc_c.Reset().unwrap();
                    c.Reset(&alloc_c, None).unwrap();
                    c.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    c.CopyBufferRegion(&back, 0, &out, 0, 8);
                    c.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                    c.Close().unwrap();
                    gpu.run(&[&c]);
                    gpu.idle();
                    let (got_word, total) = (*read, *read.add(1));
                    let ran = total.wrapping_sub(counted);
                    counted = total;
                    if round > 0 {
                        stale_word += u32::from(got_word != groups);
                        stale_count += u32::from(ran != groups);
                    }
                }
                println!(
                    "{:<34} {:<22} {:>10} {:>10}",
                    if on_copy { "a copy queue, behind 256 MB copies" } else { "another direct queue" },
                    if waits { "for A's fence" } else { "for nothing" },
                    stale_word,
                    stale_count
                );
            }
            return;
        }
        let split_only = std::env::args().nth(3).is_some();
        for (same_call, end_a, split) in [(false, false, false), (true, false, false), (true, true, false), (false, false, true), (true, false, true), (true, true, true)] {
            if split_only && !split {
                continue;
            }
            {
                for barrier in [Barrier::None, Barrier::ComputeToIndirect, Barrier::CopyToIndirect, Barrier::Full, Barrier::LegacyUav] {
                    let (mut stale_word, mut stale_count) = (0u32, 0u32);
                    let mut counted = 0u32;
                    for round in 0..rounds {
                        let groups = 1 + round % 61;
                        *written.add(1) = 1;
                        *written.add(2) = 1;
                        // A: its own dispatch, then the copy of the record.
                        alloc_a.Reset().unwrap();
                        a.Reset(&alloc_a, None).unwrap();
                        if heavy_groups > 0 {
                            a.SetComputeRootSignature(&root);
                            a.SetPipelineState(&heavy);
                            a.SetComputeRootShaderResourceView(0, record.GetGPUVirtualAddress() + 2048);
                            a.SetComputeRootUnorderedAccessView(1, scrap.GetGPUVirtualAddress());
                            a.Dispatch(heavy_groups, 1, 1);
                        }
                        a.CopyBufferRegion(&record, 0, &upload, 0, 12);
                        if end_a {
                            a.ResourceBarrier(&[transition(&record, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_GENERIC_READ)]);
                        }
                        a.Close().unwrap();
                        // B: the reads. (The first word is both the word copied out and the
                        // groups of the indirect dispatch.)
                        *written = groups;
                        alloc_b.Reset().unwrap();
                        b.Reset(&alloc_b, None).unwrap();
                        let global = |before: i32, after: i32, from: i32, to: i32| D3D12_GLOBAL_BARRIER {
                            SyncBefore: D3D12_BARRIER_SYNC(before),
                            SyncAfter: D3D12_BARRIER_SYNC(after),
                            AccessBefore: D3D12_BARRIER_ACCESS(from),
                            AccessAfter: D3D12_BARRIER_ACCESS(to),
                        };
                        let given = match barrier {
                            Barrier::None | Barrier::LegacyUav => None,
                            Barrier::ComputeToIndirect => Some(global(0x80, 0x80 | 0x800, 0x10, 0x80 | 0x200)),
                            Barrier::CopyToIndirect => Some(global(0x200, 0x80 | 0x800, 0x400, 0x80 | 0x200)),
                            Barrier::Full => Some(global(0x1, 0x1, 0, 0)),
                        };
                        if let Some(g) = &given {
                            b7.Barrier(&[D3D12_BARRIER_GROUP {
                                Type: D3D12_BARRIER_TYPE_GLOBAL,
                                NumBarriers: 1,
                                Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: g },
                            }]);
                        }
                        if barrier == Barrier::LegacyUav {
                            b.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
                        }
                        if split {
                            b.ClearRenderTargetView(view, &[0.0, 0.0, 0.0, 0.0], None);
                        }
                        b.SetComputeRootSignature(&root);
                        b.SetComputeRootShaderResourceView(0, record.GetGPUVirtualAddress());
                        b.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                        b.SetPipelineState(&copy);
                        b.Dispatch(1, 1, 1);
                        b.SetPipelineState(&count);
                        b.ExecuteIndirect(&signature, 1, &record, 0, None, 0);
                        if end_a {
                            // Back to the state A's copy takes it from.
                            b.ResourceBarrier(&[transition(&record, D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_STATE_COPY_DEST)]);
                        }
                        b.Close().unwrap();
                        if same_call {
                            gpu.run(&[&a, &b]);
                        } else {
                            gpu.run(&[&a]);
                            gpu.run(&[&b]);
                        }
                        gpu.idle();
                        // C: what B wrote, read with the queue idle before and after.
                        alloc_c.Reset().unwrap();
                        c.Reset(&alloc_c, None).unwrap();
                        c.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                        c.CopyBufferRegion(&back, 0, &out, 0, 8);
                        c.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                        c.Close().unwrap();
                        gpu.run(&[&c]);
                        gpu.idle();
                        let (got_word, total) = (*read, *read.add(1));
                        let ran = total.wrapping_sub(counted);
                        counted = total;
                        if round > 0 {
                            stale_word += u32::from(got_word != groups);
                            stale_count += u32::from(ran != groups);
                        }
                    }
                    println!(
                        "{:<22} {:<18} {:<14} {:<12} {:>10} {:>10}",
                        format!("{barrier:?}"),
                        if same_call { "in one call" } else { "in two calls" },
                        if end_a { "a transition" } else { "nothing" },
                        if split { "a clear" } else { "nothing" },
                        stale_word,
                        stale_count
                    );
                }
            }
        }
    }
}

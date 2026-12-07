//! Link mesh output signatures against the paired pixel program.
//! Removes only entire generic mesh outputs whose semantic is absent from
//! the paired pixel shader's declared ISG1 inputs (opt-in via
//! `LARP_MESH_DECLARED_PRUNE=1`). All `SV_*` system outputs and the pixel
//! shader signature itself are preserved unchanged.
use super::{
    HostShader,
    container::{self, SigElement},
    shader::Shader,
};
use crate::dxbc::u32_at;
use crate::{Container, FourCC, ShaderError};

/// Opt-in declared-signature pruning for mesh+pixel pipelines.
pub fn mesh_declared_prune_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_MESH_DECLARED_PRUNE").is_ok_and(|v| v.trim() == "1"))
}

/// Whether a translated mesh template exceeds the 32 KiB D3D12 mesh output limit.
fn mesh_requires_link(dxil: &[u8]) -> Result<bool, ShaderError> {
    let c = Container::parse(dxil)?;
    let p = c
        .part(FourCC::PSV0)
        .ok_or(ShaderError::Malformed("missing mesh PSV"))?
        .data;
    let limits = u32_at(p, 16)?;
    let bytes = |tag, limit: u32| -> Result<u64, ShaderError> {
        let Some(part) = c.part(tag) else {
            return Ok(0);
        };
        let data = part.data;
        let count = u32_at(data, 0)? as usize;
        let start = u32_at(data, 4)? as usize;
        let rows = data
            .get(start..)
            .and_then(|s| s.get(..count.checked_mul(32)?))
            .ok_or(ShaderError::Malformed("truncated mesh signature"))?;
        let scalars: u64 = rows
            .chunks_exact(32)
            .map(|r| u64::from(r[24].count_ones()))
            .sum();
        Ok(4 * scalars * u64::from(limit).next_multiple_of(32))
    };
    Ok(
        bytes(FourCC::OSG1, limits & 0xffff)? + bytes(FourCC::PSG1, limits >> 16)?
            > container::MESH_OUTPUT_LIMIT,
    )
}

/// The bytes Metal counts for the outputs of the translated mesh program `dxil`, by its own
/// layout ([`super::mesh_size`]): what its pipeline is refused for past 32,768. Metal lays the
/// outputs out in the order of the program's elements, which is the order of `PSV0`
/// ([`psv_outputs`]) and not of `OSG1`.
pub fn mesh_metal_bytes(dxil: &[u8]) -> Result<u32, ShaderError> {
    use super::mesh_size::{record_bytes, total_bytes};
    let c = Container::parse(dxil)?;
    let p = c
        .part(FourCC::PSV0)
        .ok_or(ShaderError::Malformed("missing mesh PSV"))?
        .data;
    let limits = u32_at(p, 16)?;
    let (vertex, primitive) = psv_outputs(p)?;
    Ok(total_bytes(record_bytes(&vertex), record_bytes(&primitive), limits & 0xffff, limits >> 16))
}

/// The vertex and primitive outputs of the translated mesh program whose `PSV0` part is `p`,
/// in the order of its elements, as `container::psv` writes them: kind, register and
/// components, which is all a size takes. `OSG1` and `PSG1` hold the same rows sorted by
/// register (`container::signature`), so they do not show the order `mesh_size::fit` chose:
/// counted from them, a program declared in its smallest order is as large as before it.
fn psv_outputs(p: &[u8]) -> Result<(Vec<SigElement>, Vec<SigElement>), ShaderError> {
    const SHORT: ShaderError = ShaderError::Malformed("truncated mesh PSV");
    let info = u32_at(p, 0)? as usize;
    let count = |at: usize| p.get(4 + at).map(|&n| usize::from(n)).ok_or(SHORT);
    let (inputs, outputs, prims) = (count(28)?, count(29)?, count(30)?);
    // The bindings, the names and the semantic indices, then the elements.
    let mut at = 4 + info;
    let bindings = u32_at(p, at)? as usize;
    at += 4;
    if bindings > 0 {
        at += 4 + bindings * u32_at(p, at)? as usize;
    }
    at += 4 + u32_at(p, at)? as usize;
    at += 4 + 4 * u32_at(p, at)? as usize;
    if inputs + outputs + prims == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let size = u32_at(p, at)? as usize;
    at += 4;
    if size < 16 {
        return Err(SHORT);
    }
    let element = |i: usize| -> Result<SigElement, ShaderError> {
        let e = p.get(at + i * size..).and_then(|e| e.get(..16)).ok_or(SHORT)?;
        // Rows, the first register, components with the first component and whether it
        // has a register at all, the kind.
        let (start, cols, kind) = (e[9], e[10], e[11]);
        Ok(SigElement {
            name: "".into(),
            index: 0,
            kind,
            comp: 9,
            interp: 0,
            row: (cols & 0x40 != 0).then_some(u32::from(start)),
            col: cols >> 4 & 3,
            cols: cols & 0xf,
            usage: 0,
            half: false,
        })
    };
    let range = |from: usize, n: usize| (from..from + n).map(element).collect::<Result<Vec<_>, _>>();
    Ok((range(inputs, outputs)?, range(inputs + outputs, prims)?))
}

/// Whether the host is Metal and counts the translated mesh program `dxil` over its limit. Such
/// a pipeline must not reach D3DMetal: it is made, fails when Metal first compiles it for a
/// draw ("Total mesh size (33792) exceeds the maximum mesh size allowed (32768)"), and the
/// submission that holds its indirect mesh draws may never complete (VIctory-macOS #172, as
/// its docs/macos.md has it: "Mesh pipelines over 32 KiB hang the queue"). So on such a host
/// its outputs are pruned to what the pixel stage declares ([`link_mesh_declared`]) whatever
/// `LARP_MESH_DECLARED_PRUNE` says, and a pair still over the limit is refused by the layer.
pub fn mesh_over_metal_limit(dxil: &[u8]) -> bool {
    super::host_counts_as_metal() && mesh_metal_bytes(dxil).is_ok_and(|bytes| bytes > super::mesh_size::LIMIT)
}

fn declared_inputs(pixel: &[u8]) -> Result<Vec<SigElement>, ShaderError> {
    let c = Container::parse(pixel)?;
    let part = c
        .part(FourCC::ISG1)
        .ok_or(ShaderError::Malformed("missing pixel ISG1"))?;
    let mut inputs = super::signature(part.data)?;
    for i in &mut inputs {
        i.usage = u8::MAX;
    }
    Ok(inputs)
}

fn keep_declared(output: &SigElement, inputs: &[SigElement]) -> bool {
    output.kind != 0
        || output.name.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("SV_"))
        || inputs
            .iter()
            .any(|i| i.index == output.index && i.name.eq_ignore_ascii_case(&output.name))
}

fn outputs(c: &Container<'_>, tag: FourCC) -> Result<Vec<SigElement>, ShaderError> {
    c.part(tag)
        .map(|p| super::signature(p.data))
        .transpose()
        .map(Option::unwrap_or_default)
}

/// Nonzero only if at least one complete generic mesh output can be removed.
pub fn mesh_declared_savings(mesh: &[u8], pixel: &[u8]) -> Result<u64, ShaderError> {
    if mesh_requires_link(mesh)? {
        return Ok(0);
    }
    let c = Container::parse(mesh)?;
    if !outputs(&c, FourCC::ISG1)?.is_empty() {
        return Ok(0);
    }
    let inputs = declared_inputs(pixel)?;
    let p = c
        .part(FourCC::PSV0)
        .ok_or(ShaderError::Malformed("missing mesh PSV"))?
        .data;
    let limits = u32_at(p, 16)?;
    let v = outputs(&c, FourCC::OSG1)?;
    let q = outputs(&c, FourCC::PSG1)?;
    let bytes = |els: &[SigElement], limit: u32| -> u64 {
        4 * els
            .iter()
            .filter(|e| !keep_declared(e, &inputs))
            .map(|e| u64::from(e.cols))
            .sum::<u64>()
            * u64::from(limit).next_multiple_of(32)
    };
    Ok(bytes(&v, limits & 0xffff) + bytes(&q, limits >> 16))
}

/// Translate the mesh shader with declared-signature pruning. Preserves the original PS.
pub fn link_mesh_declared(source: &[u8], pixel: &[u8]) -> Result<HostShader, ShaderError> {
    let inputs = declared_inputs(pixel)?;
    let linked = scoped_translate(source, inputs)?;
    if mesh_requires_link(&linked.dxil)? {
        return Err(ShaderError::Unsupported { offset: 0, what: "a linked mesh program over the output limit" });
    }
    Ok(linked)
}

/// Verify exact retained signatures and fixed mesh geometry metadata before
/// submitting a pruned variant. All system outputs are preserved. `linked`
/// comes from [`link_mesh_declared`], which already checked its output size.
pub fn mesh_declared_contract(
    base: &[u8],
    linked: &[u8],
    pixel: &[u8],
) -> Result<bool, ShaderError> {
    let a = Container::parse(base)?;
    let b = Container::parse(linked)?;
    let inputs = declared_inputs(pixel)?;
    for tag in [FourCC::OSG1, FourCC::PSG1] {
        let expected: Vec<_> = outputs(&a, tag)?
            .into_iter()
            .filter(|o| keep_declared(o, &inputs))
            .collect();
        if outputs(&b, tag)? != expected {
            return Ok(false);
        }
    }
    let ap = a
        .part(FourCC::PSV0)
        .ok_or(ShaderError::Malformed("missing mesh PSV"))?
        .data;
    let bp = b
        .part(FourCC::PSV0)
        .ok_or(ShaderError::Malformed("missing mesh PSV"))?
        .data;
    if ap.len() < 52 || bp.len() < 52 || u32_at(ap, 0)? != 48 || u32_at(bp, 0)? != 48 {
        return Ok(false);
    }
    Ok(ap[4..30] == bp[4..30]
        && ap[31..33] == bp[31..33]
        && ap[35..36] == bp[35..36]
        && ap[37..52] == bp[37..52]
        && outputs(&a, FourCC::ISG1)? == outputs(&b, FourCC::ISG1)?)
}

thread_local! {
    /// The paired pixel shader's declared inputs while [`link_mesh_declared`]
    /// translates; `None` (no linking) for every other translation.
    static INPUTS: std::cell::RefCell<Option<Vec<SigElement>>> = const { std::cell::RefCell::new(None) };
}

fn scoped_translate(source: &[u8], inputs: Vec<SigElement>) -> Result<HostShader, ShaderError> {
    struct Restore(Option<Vec<SigElement>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            INPUTS.set(self.0.take());
        }
    }
    let _restore = Restore(INPUTS.replace(Some(inputs)));
    super::translate(source)
}

pub(super) fn apply(shader: &mut Shader) -> Result<(), &'static str> {
    if shader.pixel && UNREAD_OUT.get() {
        return unread_inputs_out(shader);
    }
    INPUTS.with_borrow(|scope| match scope {
        Some(inputs) if shader.mesh.is_some() => link_outputs(shader, inputs),
        _ => Ok(()),
    })
}

fn link_outputs(shader: &mut Shader, inputs: &[SigElement]) -> Result<(), &'static str> {
    let prune = |outputs: &mut Vec<SigElement>| {
        let mut map = Vec::with_capacity(outputs.len());
        let mut next = 0;
        outputs.retain_mut(|o| {
            if !keep_declared(o, inputs) {
                o.cols = 0;
            }
            let keep = o.cols != 0;
            map.push(keep.then_some((next, o.cols)));
            next += u32::from(keep);
            keep
        });
        map
    };
    let mut vertex = prune(&mut shader.outputs);
    let mut primitive = prune(&mut shader.prims);
    // On a host that counts as Metal, what is left is put in the order in which it is smallest
    // again: the order chosen for all the outputs (`mesh_size::fit`, before the program was
    // lowered) need not be the smallest for those that stay.
    if super::host_counts_as_metal()
        && let Some(mesh) = shader.mesh
    {
        let (was_vertex, was_primitive) = (shader.outputs.clone(), shader.prims.clone());
        if super::mesh_size::fit(&mut shader.outputs, &mut shader.prims, mesh.max_vertices, mesh.max_primitives).is_some() {
            let moved = |map: &mut Vec<Option<(u32, u8)>>, was: &[SigElement], now: &[SigElement]| {
                for (at, _) in map.iter_mut().flatten() {
                    let element = was.get(*at as usize).ok_or("a mesh output outside its signature")?;
                    let place = now.iter().position(|e| e == element).ok_or("a mesh output lost in its new order")?;
                    *at = place as u32;
                }
                Ok::<(), &'static str>(())
            };
            moved(&mut vertex, &was_vertex, &shader.outputs)?;
            moved(&mut primitive, &was_primitive, &shader.prims)?;
        }
    }
    shader.m.link_signature_ops(&vertex, &primitive)
}

thread_local! {
    /// While [`link_mesh_read`] translates the pixel program: its arbitrary inputs with no
    /// component read are left out of its signature ([`unread_inputs_out`]).
    static UNREAD_OUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a pixel program keeps input `i`: a system value, or an arbitrary element it reads a
/// component of.
fn read(i: &SigElement) -> bool {
    i.kind != 0 || i.usage != 0
}

/// Leaves the arbitrary inputs a lowered pixel program reads no component of out of its
/// signature, and renumbers its reads of the others.
fn unread_inputs_out(shader: &mut Shader) -> Result<(), &'static str> {
    let mut map = Vec::with_capacity(shader.inputs.len());
    let mut next = 0;
    shader.inputs.retain(|i| {
        let keep = read(i);
        map.push(keep.then_some(next));
        next += u32::from(keep);
        keep
    });
    shader.m.link_input_ops(&map)
}

/// The inputs the translated pixel program `pixel` reads ([`read`]), as [`keep_declared`]
/// takes them. `ISG1` holds, beside each element's components, those the program reads
/// (`container::signature`).
fn read_inputs(pixel: &[u8]) -> Result<Vec<SigElement>, ShaderError> {
    let c = Container::parse(pixel)?;
    let part = c
        .part(FourCC::ISG1)
        .ok_or(ShaderError::Malformed("missing pixel ISG1"))?
        .data;
    let base = u32_at(part, 4)? as usize;
    let mut inputs = super::signature(part)?;
    for (n, i) in inputs.iter_mut().enumerate() {
        let reads = *part.get(base + 32 * n + 25).ok_or(ShaderError::Malformed("truncated"))?;
        i.usage = reads >> i.col;
    }
    inputs.retain(read);
    Ok(inputs)
}

/// Translates a mesh program and its pixel program anew for each other, with every arbitrary
/// element the pixel program reads no component of left out of both: of the mesh program's
/// outputs and of the pixel program's inputs. System values stay in both. `mesh` and `pixel`
/// are the console's containers, `translated` the pixel program's translation as it stands
/// (what it reads is taken from it), `quad` whether that is its quad mask variant.
///
/// For a pair Metal counts over its limit of mesh outputs whose pixel stage declares every
/// output ([`link_mesh_declared`] then leaves all of them in). An error where the two do not
/// come out matching: an input the pixel program still declares that the mesh program does
/// not write to the same register.
pub fn link_mesh_read(
    mesh: &[u8],
    pixel: &[u8],
    translated: &[u8],
    quad: bool,
) -> Result<(HostShader, HostShader), ShaderError> {
    const MISMATCH: ShaderError =
        ShaderError::Unsupported { offset: 0, what: "a linked mesh and pixel pair whose signatures do not match" };
    let linked_mesh = scoped_translate(mesh, read_inputs(translated)?)?;
    let linked_pixel = {
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                UNREAD_OUT.set(false);
            }
        }
        UNREAD_OUT.set(true);
        let _restore = Restore;
        if quad { super::translate_quad_masked(pixel) } else { super::translate(pixel) }?
    };
    let m = Container::parse(&linked_mesh.dxil)?;
    let written = [outputs(&m, FourCC::OSG1)?, outputs(&m, FourCC::PSG1)?].concat();
    let p = Container::parse(&linked_pixel.dxil)?;
    for input in outputs(&p, FourCC::ISG1)?.iter().filter(|i| i.kind == 0) {
        let matched = written.iter().any(|o| {
            o.kind == 0
                && o.index == input.index
                && o.name.eq_ignore_ascii_case(&input.name)
                && (o.row, o.col) == (input.row, input.col)
                && o.cols >= input.cols
        });
        if !matched {
            return Err(MISMATCH);
        }
    }
    Ok((linked_mesh, linked_pixel))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sig(name: &str, index: u32, kind: u8) -> SigElement {
        SigElement {
            name: name.into(),
            index,
            kind,
            comp: 9,
            interp: 0,
            row: Some(0),
            col: 0,
            cols: 4,
            usage: 0,
            half: false,
        }
    }
    #[test]
    fn declared_semantics_preserve_unused_inputs_and_system_outputs() {
        let inputs = vec![sig("TEXCOORD", 1, 0)];
        assert!(keep_declared(&sig("texcoord", 1, 0), &inputs));
        assert!(!keep_declared(&sig("TEXCOORD", 2, 0), &inputs));
        assert!(keep_declared(&sig("SV_Position", 0, 3), &[]));
        assert!(keep_declared(&sig("sv_unknown", 0, 0), &[]));
        assert!(!keep_declared(&sig("COLOR", 0, 0), &inputs));
    }
    /// Metal's size is counted in the order of the program's elements (`PSV0`), not of its
    /// registers (`OSG1`): a position, a clip distance, a float, a float4 and three more
    /// floats take 92 bytes a vertex by register and 80 with the floats together.
    #[test]
    fn metal_bytes_are_counted_in_element_order() {
        let el = |kind: u8, row: u32, cols: u8| SigElement { kind, row: Some(row), cols, ..sig("TEXCOORD", row, kind) };
        let by_register = vec![el(3, 0, 4), el(6, 1, 4), el(0, 2, 1), el(0, 3, 4), el(0, 4, 1), el(0, 5, 1), el(0, 6, 1)];
        let fitted: Vec<SigElement> = [0, 1, 3, 2, 4, 5, 6].iter().map(|&i| by_register[i].clone()).collect();
        let mesh = |elements: &[SigElement]| {
            let psv = container::psv(&container::Psv {
                stage: 13,
                flag: false,
                inputs: &[],
                outputs: elements,
                prims: &[],
                mesh: Some((super::super::shader::Mesh { max_vertices: 128, max_primitives: 128, topology: 2 }, 0)),
                geometry: None,
                bindings: &[],
                threads: [128, 1, 1],
                wave_size: None,
            });
            let signature = container::signature(elements, false);
            container::build(&[(b"PSV0", psv.as_slice()), (b"OSG1", signature.as_slice())])
        };
        assert_eq!(mesh_metal_bytes(&mesh(&by_register)).unwrap(), 92 * 128);
        assert_eq!(mesh_metal_bytes(&mesh(&fitted)).unwrap(), 80 * 128);
        // The registers' part has the same rows for both: register and mask, in that order.
        let rows = |dxil: &[u8]| -> Vec<Vec<u8>> {
            let c = Container::parse(dxil).unwrap();
            let d = c.part(FourCC::OSG1).unwrap().data;
            (0..7).map(|i| d[8 + 32 * i + 20..8 + 32 * i + 25].to_vec()).collect()
        };
        assert_eq!(rows(&mesh(&by_register)), rows(&mesh(&fitted)));
    }

    /// What a pixel program reads is taken from its `ISG1`: every system value, and each
    /// arbitrary element with a component read, wherever in its register the element starts.
    #[test]
    fn read_inputs_are_the_system_values_and_the_elements_read() {
        let el = |name: &str, index: u32, kind: u8, row: u32, col: u8, cols: u8, usage: u8| SigElement {
            row: Some(row),
            col,
            cols,
            usage,
            ..sig(name, index, kind)
        };
        let inputs = [
            el("SV_Position", 0, 3, 0, 0, 4, 0),
            el("COLOR", 0, 0, 1, 0, 4, 0),
            el("TEXCOORD", 0, 0, 2, 0, 3, 0b101),
            el("TEXCOORD", 9, 0, 2, 3, 1, 0b1),
            el("TEXCOORD", 4, 0, 3, 2, 2, 0),
        ];
        let part = container::signature(&inputs, true);
        let pixel = container::build(&[(b"ISG1", part.as_slice())]);
        let read: Vec<(String, u32, u8)> = read_inputs(&pixel).unwrap().into_iter().map(|i| (i.name, i.index, i.usage)).collect();
        assert_eq!(
            read,
            [("SV_Position".to_owned(), 0, 0), ("TEXCOORD".to_owned(), 0, 0b101), ("TEXCOORD".to_owned(), 9, 0b1)]
        );
        // What the mesh stage then keeps: its system values and the outputs read.
        let kept = read_inputs(&pixel).unwrap();
        assert!(keep_declared(&sig("TEXCOORD", 9, 0), &kept) && keep_declared(&sig("SV_ClipDistance", 0, 6), &kept));
        assert!(!keep_declared(&sig("COLOR", 0, 0), &kept) && !keep_declared(&sig("TEXCOORD", 4, 0), &kept));
    }

    #[test]
    fn declared_contract_rejects_geometry_and_retained_signature_changes() {
        let mut position = sig("SV_Position", 0, 3);
        position.row = Some(0);
        let mut uv = sig("TEXCOORD", 0, 0);
        uv.row = Some(1);
        let mut unused = sig("COLOR", 0, 0);
        unused.row = Some(2);
        let input = container::signature(&[uv.clone()], true);
        let pixel = container::build(&[(b"ISG1", input.as_slice())]);
        let mesh = |els: &[SigElement], primitives: u16| {
            let signature = container::signature(els, false);
            let mut psv = [0u8; 52];
            psv[..4].copy_from_slice(&48u32.to_le_bytes());
            psv[16..18].copy_from_slice(&128u16.to_le_bytes());
            psv[18..20].copy_from_slice(&primitives.to_le_bytes());
            psv[28] = 13;
            psv[31] = 2;
            psv[33] = els.len() as u8;
            psv[36] = els.len() as u8;
            psv[40..44].copy_from_slice(&128u32.to_le_bytes());
            container::build(&[(b"PSV0", &psv[..]), (b"OSG1", signature.as_slice())])
        };
        let base = mesh(&[position.clone(), uv.clone(), unused], 128);
        let good = mesh(&[position.clone(), uv.clone()], 128);
        assert_eq!(mesh_declared_savings(&base, &pixel).unwrap(), 2048);
        assert!(mesh_declared_contract(&base, &good, &pixel).unwrap());
        assert!(!mesh_declared_contract(&base, &mesh(&[position.clone(), uv.clone()], 64), &pixel).unwrap());
        assert!(!mesh_declared_contract(&base, &mesh(&[position.clone()], 128), &pixel).unwrap());
        uv.cols = 2;
        assert!(!mesh_declared_contract(&base, &mesh(&[position, uv], 128), &pixel).unwrap());
    }
}

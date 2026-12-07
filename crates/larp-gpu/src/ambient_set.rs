//! What the stand-in for ray-traced indirect light (`crate::ambient`) is
//! told by `LARP_AMBIENT` and its siblings, which of the title's programs
//! it follows, and its passes' shaders and constants. Plain std: nothing
//! here needs a host device.
//!
//! From VIctory-macOS (`victory-gpu/src/ambient_set.rs` at 3e9ce50,
//! GPL-3.0-or-later), which took the pass from Belobug's fork of VIctory.
//! What differs is said in `crate::ambient`.

/// What `LARP_AMBIENT` asks: `Some(false)` for `0` or `off`, `Some(true)`
/// for any other value, `None` where it is unset or empty (the host
/// decides: `crate::ambient::wanted`).
pub(crate) fn asked(value: Option<&str>) -> Option<bool> {
    let v = value.map(str::trim).filter(|v| !v.is_empty())?;
    Some(v != "0" && !v.eq_ignore_ascii_case("off"))
}

/// 0.6 looked balanced in the fork's run a2.
pub(crate) const LEVEL: f32 = 0.6;

/// Whether the stand-in `LARP_AMBIENT`'s value turns on is the estimate
/// from the frame (`crate::ambient_estimate`): any value but `constant`,
/// which is the one light for the whole picture.
pub(crate) fn estimate_asked(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim().eq_ignore_ascii_case("constant"))
}

/// `LARP_AMBIENT_LEVEL=<level>`: the light's level while it does not follow
/// the sky ([`LEVEL`] by default; 0 is no indirect diffuse light at all).
pub(crate) fn level(value: Option<&str>) -> f32 {
    value
        .and_then(|v| v.trim().parse().ok())
        .filter(|l: &f32| l.is_finite() && *l >= 0.0)
        .unwrap_or(LEVEL)
}

/// `LARP_AMBIENT_TINT=r,g,b`: the light's colour; warm white otherwise.
pub(crate) fn tint(value: Option<&str>) -> [f32; 3] {
    let set: Vec<f32> = value.unwrap_or_default().split(',').filter_map(|v| v.trim().parse().ok()).collect();
    match set[..] {
        [r, g, b] => [r, g, b],
        _ => [1.0, 0.98, 0.94],
    }
}

/// `LARP_AMBIENT_SHADE=s,r,n,t`: how much less of the light reaches creases
/// and corners, worked out from the depth image alone: strength (0 for
/// none), the radius looked at in metres, the near plane's distance, and
/// the tangent of half the vertical field of view (the last two are guesses
/// the picture is not sensitive to). Values left out keep their defaults.
pub(crate) fn shade(value: Option<&str>) -> [f32; 4] {
    let mut shade = [1.0, 0.6, 0.1, 0.45];
    overlay(&mut shade, value);
    shade
}

/// `LARP_AMBIENT_REFLECT=<part>`: the most a reflection may hold, as a part
/// of the ambient light's level (0.5 by default; 0 leaves the title's
/// reflections alone).
pub(crate) fn keep(value: Option<&str>) -> f32 {
    value
        .and_then(|v| v.trim().parse().ok())
        .filter(|k: &f32| k.is_finite() && *k >= 0.0)
        .unwrap_or(0.5)
}

/// `LARP_AMBIENT_SKY`: gain, least level and power of the light that
/// follows the sky (`gain * mean^power + least`); `off` keeps the constant
/// level. On unless `off`; `gain,least,power` sets them, values left out
/// keep their defaults.
pub(crate) fn follow(value: Option<&str>) -> Option<[f32; 3]> {
    if value.is_some_and(|v| v.trim().eq_ignore_ascii_case("off")) {
        return None;
    }
    let mut follow = [0.36, 0.05, 0.4];
    overlay(&mut follow, value);
    Some(follow)
}

/// Replaces the first values of `to` by those of the comma list `value`
/// that read as numbers, each in its place.
fn overlay(to: &mut [f32], value: Option<&str>) {
    for (to, v) in to.iter_mut().zip(value.unwrap_or_default().split(',')) {
        if let Ok(v) = v.trim().parse() {
            *to = v;
        }
    }
}

/// The program whose output the stand-in replaces, by the start of its name
/// (shader containers hold their program's name), and where it writes the
/// indirect diffuse light (R9G9B9E5 as 32-bit integers) and reads the
/// scene's depth (reversed, D32 with stencil): root parameter and place in
/// its table, in dwords. Fixed for the shader build of title build 1.0.2.1.
pub(crate) const PROGRAM: &[u8] = b"CS_ScreenProbes_TemporalResolve";
pub(crate) const LIGHT: (u8, u32) = (1, 176);
pub(crate) const DEPTH: (u8, u32) = (0, 464);

/// The program that writes the title's reflections for the last time in a
/// frame, by the start of its name, and where it writes them (R9G9B9E5 as
/// 32-bit integers).
pub(crate) const REFLECTED: &[u8] = b"CS_UpdateHistory";
pub(crate) const REFLECTIONS: (u8, u32) = (1, 40);

/// The program that draws the sky as the title reflects it, by the start of
/// its name: a small image of the whole sky, in the light's own units.
pub(crate) const SKY: &[u8] = b"ps_sky_paraboloid_reflection";

/// What a program is to the stand-in (bits; 0: nothing).
pub(crate) const RESOLVES: u8 = 1;
pub(crate) const ENDS_REFLECTIONS: u8 = 2;
pub(crate) const DRAWS_SKY: u8 = 4;

/// What the program of shader container `container` of stage `stage` (as
/// the layer names stages) is to the stand-in: the two it works after are
/// compute programs, the sky's is a pixel program, and no other stage's
/// container is searched.
pub(crate) fn role_of(stage: &str, container: &[u8]) -> u8 {
    let mut role = 0;
    match stage {
        "compute" => {
            if holds(container, PROGRAM) {
                role |= RESOLVES;
            }
            if holds(container, REFLECTED) {
                role |= ENDS_REFLECTIONS;
            }
            if holds(container, crate::ambient_estimate_set::RADIANCE_PROGRAM) {
                role |= crate::ambient_estimate_set::KEEPS;
            }
        }
        "pixel" if holds(container, SKY) => role |= DRAWS_SKY,
        _ => {}
    }
    role
}

/// What the stand-in calls a role in the log.
pub(crate) fn role_name(role: u8) -> &'static str {
    match role {
        RESOLVES => "resolves the indirect diffuse light",
        ENDS_REFLECTIONS => "writes the reflections last",
        DRAWS_SKY => "draws the sky dome",
        crate::ambient_estimate_set::KEEPS => "keeps the light the picture sends out",
        _ => "several",
    }
}

/// Whether `container` holds the bytes `name`.
fn holds(container: &[u8], name: &[u8]) -> bool {
    let Some((first, rest)) = name.split_first() else {
        return false;
    };
    let mut from = 0;
    while let Some(at) = container[from..].iter().position(|b| b == first) {
        from += at + 1;
        if container[from..].starts_with(rest) {
            return true;
        }
    }
    false
}

/// Dwords of the passes' constant buffer.
pub(crate) const CONSTANTS: usize = 16;

/// The constant buffer both shaders declare (all scalars, so four to a row
/// under any packing rule; conversions are written as casts): Wine's HLSL
/// compiler (vkd3d-shader) takes it.
const BUFFER: &str = r"
cbuffer Floor : register(b0) {
    float level; float tint_r; float tint_g; float tint_b;
    float strength; float radius; float near_z; float tan_y;
    float gain; float least; float held; float floor_part;
    float power; uint width; uint height; uint spare;
};
";

/// The pass that keeps the sky's mean: one thread reads 8x8 texels of the
/// sky dome's first slice (`width` x `height`) and stores their mean as
/// three floats. Its own pass, at the present (`crate::ambient::mean`),
/// where VIctory's shader read the dome in every thread of the light's
/// pass: there the dome is in a layout a shader may read it in.
pub(crate) fn mean_source() -> String {
    format!(
        "{BUFFER}{}",
        r"
Texture2DArray<float4> sky : register(t0);
RWByteAddressBuffer kept : register(u0);
[numthreads(1, 1, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    float3 sum = 0.0;
    const int N = 8;
    for (int y = 0; y < N; y++)
        for (int x = 0; x < N; x++) {
            // The sun's own texels are held down: it lights by itself.
            float3 there = sky.Load(int4((x * 2 + 1) * width / (N * 2), (y * 2 + 1) * height / (N * 2), 0, 0)).rgb;
            // (By comparisons: a texel that is no number counts as 0 whatever
            // the host's `clamp` makes of one.)
            there = float3(there.r > 0.0 ? there.r : 0.0, there.g > 0.0 ? there.g : 0.0, there.b > 0.0 ? there.b : 0.0);
            sum += float3(there.r < 8.0 ? there.r : 8.0, there.g < 8.0 ? there.g : 8.0, there.b < 8.0 ? there.b : 8.0);
        }
    kept.Store3(0, asuint(sum / (N * N)));
}
"
    )
}

/// The light's pass. From VIctory-macOS's shader, which keeps to what
/// Wine's HLSL compiler (vkd3d-shader 1.18 in CrossOver 26.3) takes:
/// - no `[RootSignature]`: Wine ignores it, so `crate::ambient` builds the
///   signature in code: 16 constants in `b0`, then a table of `u0`, `t0`,
///   `t1`;
/// - no `GetDimensions` (Wine has no such method on unordered views): the
///   image's size is in the constants;
/// - the shading is behind an `if`, not a conditional expression (both
///   sides of which are evaluated: 21 depth reads a texel for nothing, and
///   from a null view when there is no depth image).
///
/// Here the sky's mean is read from the three floats [`mean_source`]'s pass
/// kept (`t1`), not worked out from the dome by every thread.
pub(crate) fn source() -> String {
    format!(
        "{BUFFER}{}",
        r"
ByteAddressBuffer kept : register(t1);
// The light, from the sky's mean when it follows the sky (gain above 0).
float3 from_around() {
    float3 tint = float3(tint_r, tint_g, tint_b);
    if (gain <= 0.0) return tint * level;
    float3 mean = asfloat(kept.Load3(0));
    mean = float3(mean.r > 0.0 ? mean.r : 0.0, mean.g > 0.0 ? mean.g : 0.0, mean.b > 0.0 ? mean.b : 0.0);
    float m = dot(mean, float3(0.2126, 0.7152, 0.0722));
    // The sky's colour, half washed out (the ground lights too); a dark
    // sky has none worth following.
    const float3 NIGHT = float3(0.6, 0.75, 1.0);
    float3 hue = lerp(NIGHT, lerp(float3(1.0, 1.0, 1.0), mean / max(m, 1e-6), 0.5), saturate(m / 0.05));
    return hue * (gain * pow(max(m, 0.0), power) + least);
}
RWTexture2D<uint> light : register(u0);
Texture2D<float> depth : register(t0);
// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), (int2)size - 1), 0));
    float z = near_z / max(d, 1e-7);
    float2 ndc = ((float2)p + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}
// How much of the light from around reaches the texel: 1 in the open.
float open_to_light(int2 p, float2 size) {
    float3 c = seen(p, size);
    if (c.z > 400.0) return 1.0;
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx));
    if (dot(n, c) > 0.0) n = -n;
    float px = radius * size.y / (2.0 * tan_y * c.z);
    if (px < 1.5) return 1.0;
    px = min(px, 128.0);
    float jitter = frac(52.9829189 * frac(dot((float2)p, float2(0.06711056, 0.00583715))));
    float sum = 0.0;
    const int N = 16;
    for (int i = 0; i < N; i++) {
        float a = i * 2.399963 + jitter * 6.2831853;
        float2 o = float2(cos(a), sin(a)) * (sqrt((i + 0.5) / N) * px);
        float3 v = seen(p + (int2)round(o), size) - c;
        float vv = dot(v, v);
        float over = dot(v, n) - 0.004 * c.z - 0.005;
        sum += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
    }
    return saturate(1.0 - strength * 2.0 * sum / N);
}
float3 unpack(uint v) {
    return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2((float)(v >> 27) - 24.0);
}
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float most = max(c.r, max(c.g, c.b));
    int e = clamp((int)floor(log2(max(most, 1e-9))) + 16, 0, 31);
    float scale = exp2((float)(24 - e));
    if (most * scale >= 511.5) { e = min(e + 1, 31); scale = exp2((float)(24 - e)); }
    uint3 m = min((uint3)(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | ((uint)e << 27);
}
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    float3 around = from_around();
    // What the resolve left is not kept: without rays its inputs are never
    // written and it holds whatever their memory did.
    if (held > 0.0) {
        // Reflections: no brighter than a part of the light around.
        const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
        float3 seen_there = unpack(light[at.xy]);
        float most = dot(around, LUMA) * held;
        float has = dot(seen_there, LUMA);
        float3 floor_light = around * floor_part;
        if (has > most) light[at.xy] = pack(seen_there * (most / has));
        else if (has < dot(floor_light, LUMA)) light[at.xy] = pack(floor_light);
        return;
    }
    float open = 1.0;
    if (strength > 0.0) open = open_to_light((int2)at.xy, float2(width, height));
    light[at.xy] = pack(around * open);
}
"
    )
}

/// What one pass is given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pass {
    pub(crate) level: f32,
    pub(crate) tint: [f32; 3],
    /// Strength (0 without a depth image), radius, near plane, tangent.
    pub(crate) shade: [f32; 4],
    /// Gain, least level and power when the light follows the sky; a gain
    /// of 0 keeps the constant level.
    pub(crate) follow: [f32; 3],
    /// Above 0: the image holds reflections, held to this part of the
    /// light; 0: it is the indirect diffuse light, replaced.
    pub(crate) held: f32,
    /// The least a reflection holds, as a part of the light around.
    pub(crate) floor: f32,
    /// The image's size (the sky dome's, for the pass that keeps its mean).
    pub(crate) size: [u32; 2],
}

/// The passes' root constants, in the order their constant buffer declares
/// them.
pub(crate) fn constants(p: &Pass) -> [u32; CONSTANTS] {
    let [strength, radius, near, tan_y] = p.shade;
    let [gain, least, power] = p.follow;
    let floats = [
        p.level, p.tint[0], p.tint[1], p.tint[2], strength, radius, near, tan_y, gain, least, p.held, p.floor, power,
    ];
    let mut out = [0; CONSTANTS];
    for (to, f) in out.iter_mut().zip(floats) {
        *to = f.to_bits();
    }
    out[13..15].copy_from_slice(&p.size);
    out
}

/// What the text of `LARP_AMBIENT_FILE` sets in a running game, over what the
/// variables say: one setting a line, `#` starts a comment, a line that does
/// not read is passed over, and what the file does not name stays as the
/// variables have it.
///
/// ```text
/// off | on                   nothing is recorded | as the variables say
/// sky off | sky <gain> <least> <power>
/// level <level>              the constant light's level
/// tint <r> <g> <b>
/// shade <strength> <radius> <near> <tangent>
/// reflect <part>             0 leaves the reflections alone
/// mode constant | estimate   which stand-in (`crate::ambient_estimate`)
/// mix <mean part> <turn> <least> <most>   the estimate's (`LARP_AMBIENT_MIX`)
/// floor <share>              the estimate's (`LARP_AMBIENT_FLOOR`)
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Live {
    pub(crate) off: bool,
    /// `mode`: the estimate (`Some(true)`) or the constant light.
    pub(crate) estimate: Option<bool>,
    pub(crate) mix: Option<[f32; 4]>,
    pub(crate) floor: Option<f32>,
    pub(crate) level: Option<f32>,
    pub(crate) tint: Option<[f32; 3]>,
    /// `Some(None)`: `sky off`.
    pub(crate) follow: Option<Option<[f32; 3]>>,
    pub(crate) shade: Option<[f32; 4]>,
    pub(crate) keep: Option<f32>,
}

pub(crate) fn live(text: &str) -> Live {
    let mut live = Live::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default();
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        let rest: Vec<&str> = words.collect();
        let numbers: Vec<f32> = rest.iter().filter_map(|w| w.parse().ok()).filter(|n: &f32| n.is_finite()).collect();
        if key.eq_ignore_ascii_case("mode") {
            match rest.first().map(|w| w.to_ascii_lowercase()).as_deref() {
                Some("estimate") => live.estimate = Some(true),
                Some("constant") => live.estimate = Some(false),
                _ => {}
            }
            continue;
        }
        if numbers.len() != rest.len() && !(key.eq_ignore_ascii_case("sky") && rest.len() == 1) {
            continue;
        }
        match (key.to_ascii_lowercase().as_str(), &numbers[..]) {
            ("off", []) => live.off = true,
            ("on", []) => live.off = false,
            ("sky", []) if rest.first().is_some_and(|w| w.eq_ignore_ascii_case("off")) => live.follow = Some(None),
            ("sky", &[gain, least, power]) => live.follow = Some(Some([gain, least, power])),
            ("level", &[level]) if level >= 0.0 => live.level = Some(level),
            ("tint", &[r, g, b]) => live.tint = Some([r, g, b]),
            ("shade", &[s, r, n, t]) => live.shade = Some([s, r, n, t]),
            ("reflect", &[part]) if part >= 0.0 => live.keep = Some(part),
            ("mix", &[mean, turn, least, most]) if mean >= 0.0 && turn >= 0.0 && least >= 0.0 => {
                live.mix = Some([mean.min(1.0), turn, least, most.max(least)]);
            }
            ("floor", &[share]) if share >= 0.0 => live.floor = Some(share),
            _ => {}
        }
    }
    live
}

/// The line logged once at start when the stand-in may run.
pub(crate) fn start_line(asked: Option<bool>, level: f32, shade: [f32; 4], keep: f32, follow: Option<[f32; 3]>) -> String {
    let why = match asked {
        Some(_) => "LARP_AMBIENT",
        None => "a Mac host (LARP_AMBIENT=0 for the title's own)",
    };
    let light = match follow {
        Some([gain, least, power]) => format!(
            "an ambient light that follows the sky dome (gain {gain}, least {least}, power {power}; level {level} \
             until the dome is drawn)"
        ),
        None => format!("a constant ambient light of level {level}"),
    };
    let shaded = if shade[0] > 0.0 { "shaded from depth" } else { "not shaded" };
    let reflections =
        if keep > 0.0 { format!("reflections held to {keep} of it") } else { "reflections left alone".to_owned() };
    format!(
        "ambient light ({why}): while no host ray tracing runs, the screen probes' indirect diffuse light is replaced \
         by {light}, {shaded}; {reflections}"
    )
}

/// What the start line adds where the stand-in is the estimate.
pub(crate) fn estimate_line(floor: f32, mix: [f32; 4]) -> String {
    let [mean, turn, least, most] = mix;
    format!(
        "ambient light: it is estimated from the frame (the light the picture's surfaces send out, spread with its \
         direction; the slow mean's part {mean}, turn {turn}, between {least} and {most} times the light around), no \
         less than {floor} of the light above; LARP_AMBIENT=constant for that light alone"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unset or empty leaves the choice to the host; `0` and `off` turn the
    /// stand-in off; anything else turns it on.
    #[test]
    fn the_variable_says_on_off_or_nothing() {
        for unset in [None, Some(""), Some("  ")] {
            assert_eq!(asked(unset), None, "{unset:?}");
        }
        for off in ["0", " 0 ", "off", "OFF"] {
            assert_eq!(asked(Some(off)), Some(false), "{off:?}");
        }
        for on in ["1", "on", "yes", "0.6", "2"] {
            assert_eq!(asked(Some(on)), Some(true), "{on:?}");
        }
    }

    #[test]
    fn the_estimate_is_the_stand_in_unless_the_constant_is_named() {
        for estimate in [None, Some("1"), Some("estimate"), Some("on")] {
            assert!(estimate_asked(estimate), "{estimate:?}");
        }
        assert!(!estimate_asked(Some(" Constant ")));
        assert_eq!(asked(Some("constant")), Some(true));
    }

    #[test]
    fn levels_and_colours_keep_their_defaults_when_unreadable() {
        assert_eq!(level(None), LEVEL);
        assert_eq!(level(Some("x")), LEVEL);
        assert_eq!(level(Some("-1")), LEVEL);
        assert_eq!(level(Some("inf")), LEVEL);
        assert_eq!(level(Some(" 0 ")), 0.0);
        assert_eq!(level(Some("1.4")), 1.4);
        assert_eq!(tint(None), [1.0, 0.98, 0.94]);
        assert_eq!(tint(Some("1,2")), [1.0, 0.98, 0.94]);
        assert_eq!(tint(Some("0.5, 0.25,1")), [0.5, 0.25, 1.0]);
        assert_eq!(shade(None), [1.0, 0.6, 0.1, 0.45]);
        assert_eq!(shade(Some("0")), [0.0, 0.6, 0.1, 0.45]);
        assert_eq!(shade(Some("0.5,x,0.2")), [0.5, 0.6, 0.2, 0.45]);
        assert_eq!(keep(None), 0.5);
        assert_eq!(keep(Some("-2")), 0.5);
        assert_eq!(keep(Some("0")), 0.0);
        assert_eq!(follow(None), Some([0.36, 0.05, 0.4]));
        assert_eq!(follow(Some(" off ")), None);
        assert_eq!(follow(Some("0.5")), Some([0.5, 0.05, 0.4]));
        assert_eq!(follow(Some("0.5,0.1,0.3")), Some([0.5, 0.1, 0.3]));
    }

    /// Programs are known by the start of their name, anywhere in the
    /// container, in the stage they are of; other programs are nothing to
    /// the stand-in.
    #[test]
    fn programs_are_known_by_name_and_stage() {
        let container = |name: &str| {
            let mut c = vec![0u8; 300];
            c.extend_from_slice(name.as_bytes());
            c.extend_from_slice(b"_Wrapped\0\x01\x02");
            c
        };
        let resolve = container("CS_ScreenProbes_TemporalResolve_ReflectiveCaustics_a911b49c");
        assert_eq!(role_of("compute", &resolve), RESOLVES);
        assert_eq!(role_of("pixel", &resolve), 0);
        assert_eq!(role_of("compute", &container("CS_ScreenProbes_TemporalResolve_CB_a1c765aa")), RESOLVES);
        assert_eq!(role_of("compute", &container("CS_UpdateHistory_e877ef6e")), ENDS_REFLECTIONS);
        let sky = container("ps_sky_paraboloid_reflection_c3dfdbd9");
        assert_eq!(role_of("pixel", &sky), DRAWS_SKY);
        assert_eq!(role_of("vertex", &sky), 0);
        assert_eq!(role_of("compute", &container("CS_ScreenProbes_ActivateRays_d60186e6")), 0);
        assert_eq!(role_of("compute", &container("CS_ScreenProbes_TemporalResolv")), 0);
        assert_eq!(role_of("compute", b""), 0);
        // A name cut off by the container's end, and one after a false start.
        assert_eq!(role_of("compute", &PROGRAM[..PROGRAM.len() - 1]), 0);
        assert_eq!(role_of("compute", b"CS_CS_ScreenProbes_TemporalResolve"), RESOLVES);
        assert!(holds(b"aab", b"ab") && !holds(b"aab", b"ba") && !holds(b"ab", b""));
    }

    /// The constants go out in the order the shaders declare them, the
    /// size after the thirteen floats.
    #[test]
    fn constants_follow_the_shaders() {
        let p = Pass {
            level: 0.6,
            tint: [1.0, 0.98, 0.94],
            shade: [1.0, 0.6, 0.1, 0.45],
            follow: [0.36, 0.05, 0.4],
            held: 0.5,
            floor: 0.25,
            size: [1920, 1080],
        };
        let c = constants(&p);
        let floats: Vec<f32> = c[..13].iter().map(|&w| f32::from_bits(w)).collect();
        assert_eq!(floats, [0.6, 1.0, 0.98, 0.94, 1.0, 0.6, 0.1, 0.45, 0.36, 0.05, 0.5, 0.25, 0.4]);
        assert_eq!(c[13..], [1920, 1080, 0]);
        for source in [source(), mean_source()] {
            let declared = declared(&source);
            assert_eq!(declared.len(), CONSTANTS);
            assert_eq!(declared[0], "level");
            assert_eq!(declared[10], "held");
            assert_eq!(declared[12..], ["power", "width", "height", "spare"]);
        }
    }

    /// The names a shader source's constant buffer declares, in order.
    fn declared(source: &str) -> Vec<String> {
        let buffer = source.split_once("cbuffer").map_or("", |(_, rest)| rest);
        let body = buffer.split_once('{').and_then(|(_, rest)| rest.split_once('}'));
        body.map_or("", |(body, _)| body)
            .split(';')
            .filter_map(|decl| decl.split_whitespace().nth(1).map(str::to_owned))
            .collect()
    }

    /// What Wine's HLSL compiler (vkd3d-shader) does not take is not in the
    /// sources: a root signature attribute (ignored there, so the signature
    /// is built in code), `GetDimensions` on an unordered view (it has no
    /// such method; sizes are constants), resource arrays.
    #[test]
    fn the_sources_keep_to_what_wine_compiles() {
        for source in [source(), mean_source()] {
            for refused in ["RootSignature", "GetDimensions", "NonUniformResourceIndex", "[]"] {
                assert!(!source.contains(refused), "{refused}");
            }
            for needed in ["register(b0)", "register(u0)", "register(t0)", "void main("] {
                assert!(source.contains(needed), "{needed}");
            }
            assert!(source.is_ascii());
        }
        assert!(source().contains("register(t1)") && source().contains("numthreads(8, 8, 1)"));
    }

    /// The file names settings by a word; what it does not name, or names
    /// with numbers that do not read, stays unset.
    #[test]
    fn the_file_sets_what_its_lines_name() {
        assert_eq!(live(""), Live::default());
        assert_eq!(live("off\n"), Live { off: true, ..Live::default() });
        assert_eq!(live("off\non # back\n"), Live::default());
        let set = live("sky 0.2 0.01 0.5\nlevel 0.3\ntint 1 0.9 0.8\nshade 0 0.6 0.1 0.45\nreflect 0\n");
        assert_eq!(
            set,
            Live {
                level: Some(0.3),
                tint: Some([1.0, 0.9, 0.8]),
                follow: Some(Some([0.2, 0.01, 0.5])),
                shade: Some([0.0, 0.6, 0.1, 0.45]),
                keep: Some(0.0),
                ..Live::default()
            }
        );
        let estimate = live("mode Estimate\nmix 0.3 1 0.2 0.1\nfloor 0.5\n");
        assert_eq!(
            estimate,
            Live { estimate: Some(true), mix: Some([0.3, 1.0, 0.2, 0.2]), floor: Some(0.5), ..Live::default() }
        );
        assert_eq!(live("mode constant").estimate, Some(false));
        assert_eq!(live("mode other"), Live::default());
        assert_eq!(live("SKY Off"), Live { follow: Some(None), ..Live::default() });
        for unread in ["level", "level x", "level -1", "level 1 2", "sky 1 2", "sky on", "tint 1 2", "reflect inf", "bright 3"] {
            assert_eq!(live(unread), Live::default(), "{unread}");
        }
    }

    #[test]
    fn the_start_line_says_what_is_on() {
        let line = start_line(None, 0.6, [1.0, 0.6, 0.1, 0.45], 0.5, Some([0.36, 0.05, 0.4]));
        assert!(line.starts_with("ambient light (a Mac host"), "{line}");
        assert!(line.contains("follows the sky dome (gain 0.36, least 0.05, power 0.4"), "{line}");
        assert!(line.ends_with("shaded from depth; reflections held to 0.5 of it"), "{line}");
        let plain = start_line(Some(true), 1.4, [0.0, 0.6, 0.1, 0.45], 0.0, None);
        assert!(plain.starts_with("ambient light (LARP_AMBIENT)"), "{plain}");
        assert!(plain.contains("a constant ambient light of level 1.4, not shaded; reflections left alone"), "{plain}");
    }
}

//! What the estimate of indirect light (`crate::ambient_estimate`) is told,
//! the title's program it follows beside the constant stand-in's, and its
//! passes' shader and constants. Plain std: nothing here needs a host
//! device.
//!
//! From VIctory-macOS (`victory-gpu/src/ambient_estimate_set.rs` at 3e9ce50,
//! GPL-3.0-or-later), which took the estimate from avatarmanz's fork of
//! VIctory (VIctory-7900XTX at 9576c45f). What differs is said in
//! `crate::ambient_estimate`.

/// How a texel's light is put together from the points' and the slow mean:
/// the part of it that is the slow mean of the whole picture; how strongly
/// the points' directions turn it by the texel's normal; and the least and
/// the most it may be, as multiples of the points' mean there.
///
/// The fork's numbers, which VIctory-macOS keeps, are 0.2, 1.2, 0.2 and
/// 2.5. These were chosen by eye here, in a room of the title by day
/// (2026-12-07, with [`FLOOR`]): a little more turn and a wider span, so
/// that a surface facing a window stands apart from one facing away.
pub(crate) const MIX: [f32; 4] = [0.2, 1.5, 0.15, 3.0];

/// `LARP_AMBIENT_MIX=<mean part>,<turn>,<least>,<most>`: [`MIX`] with the
/// values given in their places (one left out or unreadable keeps its
/// default; the mean part is held to 0..1, the others to 0 and above, the
/// most to no less than the least).
pub(crate) fn mix(value: Option<&str>) -> [f32; 4] {
    let mut mix = MIX;
    for (to, v) in mix.iter_mut().zip(value.unwrap_or_default().split(',')) {
        if let Some(v) = v.trim().parse().ok().filter(|v: &f32| v.is_finite() && *v >= 0.0) {
            *to = v;
        }
    }
    mix[0] = mix[0].min(1.0);
    mix[3] = mix[3].max(mix[2]);
    mix
}

/// What `LARP_AMBIENT_FLOOR` is when unset. VIctory-macOS has 0.3; in a
/// room by day that much of the sky's light, the same on every surface,
/// left the room as flat as the constant stand-in (2026-12-07). Not looked
/// at by night or in a room with no window on screen, where the floor is
/// most of the light.
pub(crate) const FLOOR: f32 = 0.1;

/// `LARP_AMBIENT_FLOOR=<share>`: the least any texel gets, as a share of
/// the constant stand-in's light (`crate::ambient`: by default the light
/// that follows the sky dome, `gain * mean^power + least`). The share cuts
/// the sky's part; the formula's least level, the night's, is kept whole.
/// 0: no floor, the estimate alone. 1: never darker than the constant
/// stand-in.
///
/// Where little light is on screen the estimate has nothing to spread: a
/// room lit only by its own bounce (the windows off screen, no lamp, no sun
/// patch) settles at black, since each frame's light is the walls' colour
/// times the last frame's. The floor is the light from what is not on
/// screen.
pub(crate) fn floor(value: Option<&str>) -> f32 {
    value
        .and_then(|v| v.trim().parse().ok())
        .filter(|s: &f32| s.is_finite() && *s >= 0.0)
        .unwrap_or(FLOOR)
}

/// What the floor is made of, as the passes are given it ([`Pass::sky`],
/// [`Pass::floor`]): `share` of the constant stand-in's light, which is
/// `level` times `tint`, or with `follow` (gain, least, power) and the sky
/// dome's mean kept (`dome`) follows that mean.
pub(crate) fn floor_of(share: f32, level: f32, tint: [f32; 3], follow: Option<[f32; 3]>, dome: bool) -> ([f32; 3], [f32; 3]) {
    match follow.filter(|_| dome && share > 0.0) {
        // The sky's part cut to the share, the least level whole.
        Some([gain, least, power]) => ([gain * share, least, power], [0.0; 3]),
        // The constant light (also until the dome's mean is kept).
        None => ([0.0, 0.0, 1.0], tint.map(|t| t * level * share)),
    }
}

/// The program that keeps the light visible surfaces send out, for the
/// title's own screen traces, by the start of its name, and where it writes
/// that light (an R11G11B10_FLOAT image half the picture's size): root
/// parameter and place in its table, in dwords. Fixed for the shader build
/// of title build 1.0.2.1.
pub(crate) const RADIANCE_PROGRAM: &[u8] = b"CS_CacheScreenSpaceRadiance";
pub(crate) const RADIANCE: (u8, u32) = (1, 16);

/// What that program is to the stand-in (a bit beside
/// `crate::ambient_set`'s): it keeps the light the picture sends out.
pub(crate) const KEEPS: u8 = 8;

/// Cells the picture's light is averaged in, and points the light around is
/// worked out at.
pub(crate) const CX: u32 = 64;
pub(crate) const CY: u32 = 36;
pub(crate) const CELLS: u32 = CX * CY;
pub(crate) const PX: u32 = 160;
pub(crate) const PY: u32 = 90;

/// Bytes of the cells' buffer (their light, the slow mean, their places,
/// the floor's light) and of the points' (three `float4` a point).
pub(crate) const CELL_BYTES: u64 = (2 * CELLS as u64 + 2) * 16;
pub(crate) const POINT_BYTES: u64 = PX as u64 * PY as u64 * 48;

/// The time constant with which the slow mean of the light around settles,
/// in milliseconds, and the factor of a change (either way) that is taken
/// at once, as a new room is.
pub(crate) const SETTLE_MS: f32 = 250.0;
pub(crate) const JUMP: f32 = 3.0;

/// The milliseconds a keeping counts for, `since` those after the one
/// before (`None`: the first): a frame of 33 for the first and after a
/// pause of over a second, 1 for two in one millisecond.
pub(crate) fn frame_ms(since: Option<u64>) -> f32 {
    match since {
        Some(0) => 1.0,
        Some(ms) if ms <= 1000 => ms as f32,
        _ => 33.0,
    }
}

/// The share of the way the slow mean goes at a keeping that counts for
/// `frame_ms`: the same share a second whatever the frame rate.
pub(crate) fn follow(frame_ms: f32) -> f32 {
    1.0 - (-frame_ms / SETTLE_MS).exp()
}

/// The passes. From VIctory-macOS's shader, which keeps to what Wine's HLSL
/// compiler takes (no root signature attribute, no `GetDimensions`, no
/// `isnan`, casts for conversions, an all-scalar constant buffer, one
/// `main` chosen by a `#define`). Here:
/// - both buffers are read and written through raw views (`u1`, `u2`): one
///   view a buffer in place of a structured and a raw one;
/// - the floor's sky light comes from the three floats `crate::ambient`
///   keeps of the sky dome's mean (`t1`), not from the dome itself;
/// - no pass bounds what the air scatters, and what the title's resolve
///   left never counts.
pub(crate) const SOURCE: &str = r#"
#define CX 64
#define CY 36
#define CELLS 2304
#define PX 160
#define PY 90
#define FLOOR_AT (2 * CELLS + 1)
cbuffer Set : register(b0) {
    float level; float strength; float radius; float near_z;
    float tan_y; float follow; float jump; uint width;
    uint height; uint no_depth; float dt; float held;
    float mean_part; float turn; float least_part; float most_part;
    float sky_gain; float sky_least; float sky_power; float floor_r;
    float floor_g; float floor_b; uint spare0; uint spare1;
};
// Cells, a float4 each: the light they send out (then, at CELLS, the slow
// mean), from CELLS + 1 on where they are, and at FLOOR_AT the least light
// any texel gets.
RWByteAddressBuffer cells : register(u1);
// Points, three float4 each: red, green and blue, each a direction and a mean.
RWByteAddressBuffer points : register(u2);
float4 cell(uint i) { return asfloat(cells.Load4(i * 16)); }
float4 point_part(uint i) { return asfloat(points.Load4(i * 16)); }
float luma(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }

#ifdef SEES
Texture2D<float> depth : register(t0);
// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), (int2)size - 1), 0));
    float z = min(near_z / max(d, 1e-7), 1000.0);
    float2 ndc = ((float2)p + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}
#endif

#ifdef PACKS
float3 unpack(uint v) {
    return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2((float)(v >> 27) - 24.0);
}
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    int e = clamp((int)floor(log2(max(top, 1e-9))) + 16, 0, 31);
    float scale = exp2((float)(24 - e));
    if (top * scale >= 511.5) { e = min(e + 1, 31); scale = exp2((float)(24 - e)); }
    uint3 m = min((uint3)(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | ((uint)e << 27);
}
#endif

#ifdef KEEP
Texture2D<float4> radiance : register(t0);
[numthreads(8, 4, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    float3 sum = 0.0;
    for (uint y = 0; y < 5; y++)
        for (uint x = 0; x < 5; x++) {
            uint2 p = (uint2)(((float2)at.xy + (float2(x, y) + 0.5) / 5.0) * float2(width, height) / float2(CX, CY));
            float3 c = radiance.Load(int3(p, 0)).rgb;
            // Neither negative, infinite nor a NaN (a comparison with one
            // is false).
            bool sane = c.r >= 0.0 && c.g >= 0.0 && c.b >= 0.0 && c.r < 65100.0 && c.g < 65100.0 && c.b < 65100.0;
            if (!sane) c = float3(0.0, 0.0, 0.0);
            // Lamps and glints count, but not for everything.
            sum += c / max(1.0, luma(c) / 20.0);
        }
    cells.Store4((at.y * CX + at.x) * 16, asuint(float4(sum / 25.0, 1.0)));
}
#endif

#ifdef MEAN
ByteAddressBuffer sky_mean : register(t1);
[numthreads(1, 1, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    float3 sum = 0.0;
    for (uint i = 0; i < CELLS; i++) sum += cell(i).rgb;
    float4 was = cell(CELLS);
    float3 mean = sum / CELLS;
    // A change of more than `jump` times either way is followed at once,
    // as a new room is.
    float a = max(luma(mean), 1e-5), b = max(luma(was.rgb), 1e-5);
    bool jumped = jump > 0.0 && max(a / b, b / a) > jump;
    // Its fourth part: seconds since the light around last jumped (from
    // 0.001; 0: nothing kept yet).
    float age = 0.001;
    if (was.a > 0.0 && !jumped) {
        age = was.a + dt;
        mean = lerp(was.rgb, mean, follow);
    }
    cells.Store4(CELLS * 16, asuint(float4(mean, age)));
    // The floor: the least any texel gets, the light from what is not on
    // screen. A share of the constant stand-in's light: of its level and
    // colour, or (gain above 0) of the light that follows the sky dome.
    float3 least_light = float3(floor_r, floor_g, floor_b);
    if (sky_gain > 0.0) {
        float3 dome = asfloat(sky_mean.Load3(0));
        dome = float3(dome.r > 0.0 ? dome.r : 0.0, dome.g > 0.0 ? dome.g : 0.0, dome.b > 0.0 ? dome.b : 0.0);
        float m = luma(dome);
        // The sky's colour, half washed out; a dark sky has none worth
        // following.
        const float3 NIGHT = float3(0.6, 0.75, 1.0);
        float3 hue = lerp(NIGHT, lerp(float3(1.0, 1.0, 1.0), dome / max(m, 1e-6), 0.5), saturate(m / 0.05));
        least_light = hue * (sky_gain * pow(max(m, 0.0), sky_power) + sky_least);
    }
    cells.Store4(FLOOR_AT * 16, asuint(float4(least_light, 1.0)));
}
#endif

#ifdef PLACE
[numthreads(8, 4, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    float3 p = seen((int2)(((float2)at.xy + 0.5) * size / float2(CX, CY)), size);
    cells.Store4((CELLS + 1 + at.y * CX + at.x) * 16, asuint(float4(p, p.z * p.z)));
}
#endif

#ifdef GATHER
[numthreads(8, 2, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    float3 p = seen((int2)(((float2)at.xy + 0.5) * size / float2(PX, PY)), size);
    float r2 = 0.25 + 0.0025 * p.z * p.z;
    float whole = 0.0;
    float3 toward = 0.0, light = 0.0, red = 0.0, green = 0.0, blue = 0.0;
    for (uint i = 0; i < CELLS; i++) {
        float4 c = cell(CELLS + 1 + i);
        float3 L = cell(i).rgb;
        float3 d = c.xyz - p;
        float dd = dot(d, d);
        float w = c.w / (dd + r2);
        float3 dir = d / sqrt(dd + 0.25 * r2);
        whole += w;
        toward += w * dir;
        light += w * L;
        red += w * L.r * dir;
        green += w * L.g * dir;
        blue += w * L.b * dir;
    }
    whole = max(whole, 1e-6);
    light /= whole;
    toward /= whole;
    uint at0 = (at.y * PX + at.x) * 48;
    points.Store4(at0, asuint(float4(red / whole - light.r * toward, light.r)));
    points.Store4(at0 + 16, asuint(float4(green / whole - light.g * toward, light.g)));
    points.Store4(at0 + 32, asuint(float4(blue / whole - light.b * toward, light.b)));
}
#endif

#ifdef RAISE
RWTexture2D<uint> light : register(u0);
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    float2 size = float2(width, height);
    int2 p = (int2)at.xy;
    float4 around = cell(CELLS);
    // Without the scene's depth: the slow mean alone.
    float3 found = around.rgb * level;
    // How open the texel is (1 without depth).
    float open = 1.0;
    if (no_depth == 0) {
        float3 c = seen(p, size);
        float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
        float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
        float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
        float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
        float3 n = normalize(cross(dy, dx) + float3(0.0, 0.0, -1e-9));
        if (dot(n, c) > 0.0) n = -n;
        float px = min(radius * size.y / (2.0 * tan_y * c.z), 128.0);
        float noise = frac(52.9829189 * frac(dot((float2)p, float2(0.06711056, 0.00583715))));
        if (strength > 0.0 && px >= 1.5 && c.z < 400.0) {
            float shut = 0.0;
            const int N = 12;
            for (int i = 0; i < N; i++) {
                float a = i * 2.399963 + noise * 6.2831853;
                float2 o = float2(cos(a), sin(a)) * (sqrt((i + 0.5) / N) * px);
                float3 v = seen(p + (int2)round(o), size) - c;
                float vv = dot(v, v);
                float over = dot(v, n) - 0.004 * c.z - 0.005;
                shut += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
            }
            open = saturate(1.0 - strength * 2.0 * shut / N);
        }
        // Between the four points around, those at its own depth first;
        // which four is dithered a little.
        float2 g = ((float2)p + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5;
        int2 g0 = (int2)floor(g);
        float2 f = g - (float2)g0;
        float4 sr = 0.0, sg = 0.0, sb = 0.0;
        float sum = 0.0;
        for (int k = 0; k < 4; k++) {
            int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX - 1, PY - 1));
            float z = seen((int2)(((float2)q + 0.5) * size / float2(PX, PY)), size).z;
            float bx = (k & 1) != 0 ? f.x : 1.0 - f.x;
            float by = (k >> 1) != 0 ? f.y : 1.0 - f.y;
            float w = (bx * by + 1e-3) / (0.02 + abs(z - c.z) / c.z);
            uint at0 = (uint)(q.y * PX + q.x) * 3;
            sr += w * point_part(at0);
            sg += w * point_part(at0 + 1);
            sb += w * point_part(at0 + 2);
            sum += w;
        }
        float3 all = float3(sr.w, sg.w, sb.w) / sum;
        float3 lit = all + turn * float3(dot(sr.xyz, n), dot(sg.xyz, n), dot(sb.xyz, n)) / sum;
        lit = clamp(lit, least_part * all, most_part * all);
        found = lerp(lit, around.rgb, mean_part) * level * open;
    }
    // No less than the floor, shaded as the estimate is.
    found = max(found, cell(FLOOR_AT).rgb * open);
    light[at.xy] = pack(found);
}
#endif

#ifdef HOLD
RWTexture2D<uint> light : register(u0);
// Reflections: no brighter than a part of the light around the point seen
// there (the slow mean's part of it as for the light itself).
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    uint2 q = min((uint2)(((float2)at.xy + 0.5) / float2(width, height) * float2(PX, PY)), uint2(PX - 1, PY - 1));
    uint at0 = (q.y * PX + q.x) * 3;
    float3 seen_there = float3(point_part(at0).w, point_part(at0 + 1).w, point_part(at0 + 2).w);
    float cap = max(luma(lerp(seen_there, cell(CELLS).rgb, mean_part)) * level, luma(cell(FLOOR_AT).rgb)) * held;
    float3 there = unpack(light[at.xy]);
    float has = luma(there);
    if (has > cap) light[at.xy] = pack(there * (cap / has));
}
#endif
"#;

/// The passes of [`SOURCE`], by the `#define` that chooses each.
pub(crate) const KEEP: &str = "KEEP";
pub(crate) const MEAN: &str = "MEAN";
pub(crate) const PLACE: &str = "PLACE";
pub(crate) const GATHER: &str = "GATHER";
pub(crate) const RAISE: &str = "RAISE";
pub(crate) const HOLD: &str = "HOLD";

/// The source of pass `pass`: [`SOURCE`] after the `#define`s that choose
/// its `main` and the helpers it uses.
pub(crate) fn part(pass: &str) -> String {
    let helpers = match pass {
        PLACE | GATHER => "#define SEES\n",
        RAISE => "#define SEES\n#define PACKS\n",
        HOLD => "#define PACKS\n",
        _ => "",
    };
    format!("#define {pass}\n{helpers}{SOURCE}")
}

/// What one pass is given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pass {
    /// The share of the estimate.
    pub(crate) level: f32,
    /// Strength, radius, near plane, tangent of half the vertical field of
    /// view (`crate::ambient_set::shade`).
    pub(crate) shade: [f32; 4],
    /// The share of the way the slow mean goes at this keeping, the factor
    /// of a change it takes at once, and the seconds the keeping counts for.
    pub(crate) follow: f32,
    pub(crate) jump: f32,
    pub(crate) dt: f32,
    /// The size of the image the pass reads or writes.
    pub(crate) size: [u32; 2],
    /// No depth image: the slow mean alone is written.
    pub(crate) no_depth: bool,
    /// The most a reflection may hold, as a part of the light around.
    pub(crate) held: f32,
    /// [`mix`]: the slow mean's part, the turn, the least and the most.
    pub(crate) mix: [f32; 4],
    /// The floor ([`floor_of`]): gain (0: `floor` is the floor's light),
    /// least level and power of its sky part; its light without one.
    pub(crate) sky: [f32; 3],
    pub(crate) floor: [f32; 3],
}

/// Dwords of the passes' constant buffer.
pub(crate) const CONSTANTS: usize = 24;

/// A pass's root constants, in the order the constant buffer declares them
/// (all scalars, so four to a row whatever the compiler's packing).
pub(crate) fn constants(p: &Pass) -> [u32; CONSTANTS] {
    let [strength, radius, near, tan_y] = p.shade;
    let mut out = [0; CONSTANTS];
    for (to, f) in out.iter_mut().zip([p.level, strength, radius, near, tan_y, p.follow, p.jump]) {
        *to = f.to_bits();
    }
    out[7..10].copy_from_slice(&[p.size[0], p.size[1], u32::from(p.no_depth)]);
    out[10..12].copy_from_slice(&[p.dt, p.held].map(f32::to_bits));
    out[12..16].copy_from_slice(&p.mix.map(f32::to_bits));
    out[16..19].copy_from_slice(&p.sky.map(f32::to_bits));
    out[19..22].copy_from_slice(&p.floor.map(f32::to_bits));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mix_and_the_floor_keep_their_defaults_when_unreadable() {
        assert_eq!(mix(None), MIX);
        assert_eq!(mix(Some("0.5")), [0.5, 1.5, 0.15, 3.0]);
        assert_eq!(mix(Some("2,x,3,1")), [1.0, 1.5, 3.0, 3.0]);
        assert_eq!(floor(None), FLOOR);
        assert_eq!(floor(Some("-1")), FLOOR);
        assert_eq!(floor(Some(" 0 ")), 0.0);
    }

    /// The floor is a share of the constant light: of the sky's part where
    /// the light follows the dome and its mean is kept, the least level
    /// whole; of the level and colour otherwise.
    #[test]
    fn the_floor_is_a_share_of_the_constant_light() {
        let (sky, floor) = floor_of(0.3, 0.6, [1.0, 0.5, 0.25], Some([0.36, 0.05, 0.4]), true);
        assert!((sky[0] - 0.108).abs() < 1e-6 && sky[1..] == [0.05, 0.4] && floor == [0.0; 3]);
        let (sky, floor) = floor_of(0.5, 0.6, [1.0, 0.5, 0.25], Some([0.36, 0.05, 0.4]), false);
        assert_eq!((sky, floor), ([0.0, 0.0, 1.0], [0.3, 0.15, 0.075]));
        let (sky, _) = floor_of(0.0, 0.6, [1.0; 3], Some([0.36, 0.05, 0.4]), true);
        assert_eq!(sky[0], 0.0);
    }

    #[test]
    fn the_slow_mean_goes_the_same_share_a_second_at_any_frame_rate() {
        assert_eq!(frame_ms(None), 33.0);
        assert_eq!(frame_ms(Some(0)), 1.0);
        assert_eq!(frame_ms(Some(40)), 40.0);
        assert_eq!(frame_ms(Some(5000)), 33.0);
        let (one, two) = (follow(100.0), follow(50.0));
        assert!((1.0 - (1.0 - two) * (1.0 - two) - one).abs() < 1e-6);
    }

    /// The constants go out in the order the shader declares them.
    #[test]
    fn constants_follow_the_shader() {
        let p = Pass {
            level: 1.0,
            shade: [1.0, 0.6, 0.1, 0.45],
            follow: 0.25,
            jump: 3.0,
            dt: 0.033,
            size: [1280, 720],
            no_depth: true,
            held: 0.5,
            mix: MIX,
            sky: [0.108, 0.05, 0.4],
            floor: [0.1, 0.2, 0.3],
        };
        let c = constants(&p);
        let f = |i: usize| f32::from_bits(c[i]);
        assert_eq!([f(0), f(1), f(2), f(3), f(4), f(5), f(6)], [1.0, 1.0, 0.6, 0.1, 0.45, 0.25, 3.0]);
        assert_eq!(c[7..10], [1280, 720, 1]);
        assert_eq!([f(10), f(11)], [0.033, 0.5]);
        assert_eq!([f(12), f(13), f(14), f(15)], MIX);
        assert_eq!([f(16), f(17), f(18), f(19), f(20), f(21)], [0.108, 0.05, 0.4, 0.1, 0.2, 0.3]);
        let buffer = SOURCE.split_once("cbuffer").and_then(|(_, rest)| rest.split_once('{')).and_then(|(_, rest)| rest.split_once('}'));
        let declared: Vec<&str> =
            buffer.map_or("", |(body, _)| body).split(';').filter_map(|d| d.split_whitespace().nth(1)).collect();
        assert_eq!(declared.len(), CONSTANTS);
        assert_eq!(declared[..8], ["level", "strength", "radius", "near_z", "tan_y", "follow", "jump", "width"]);
        assert_eq!(declared[8..12], ["height", "no_depth", "dt", "held"]);
        assert_eq!(declared[16..22], ["sky_gain", "sky_least", "sky_power", "floor_r", "floor_g", "floor_b"]);
    }

    /// Every pass has its own `main`, and none uses what Wine's compiler
    /// does not take.
    #[test]
    fn each_pass_has_a_main_wine_compiles() {
        for pass in [KEEP, MEAN, PLACE, GATHER, RAISE, HOLD] {
            let source = part(pass);
            assert!(source.starts_with(&format!("#define {pass}\n")), "{pass}");
            assert!(SOURCE.contains(&format!("#ifdef {pass}\n")), "{pass}");
        }
        for refused in ["RootSignature", "GetDimensions", "isnan", "isinf", "RWStructuredBuffer", "[]"] {
            assert!(!SOURCE.contains(refused), "{refused}");
        }
        assert!(SOURCE.is_ascii());
        assert_eq!(CELL_BYTES, 73_760);
        assert_eq!(POINT_BYTES, 691_200);
    }
}

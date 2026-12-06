//! `LARP_DISPATCH_STATS=<file>`: what the title's dispatches run, summed by
//! host pipeline since the start and written to the file every 64 frames: a
//! line for each pipeline with its threads per group, how many direct and
//! how many indirect dispatches it had, the groups its direct ones asked
//! for in all, and its name (the program's hash).
//!
//! Why: a host that cannot say which program its card's time goes to. Under
//! Apple's D3DMetal the layer's own sums of the card's time are zeros
//! ([`crate::cardzones`]), and what times the card there
//! (`tools/macos/metal-profile.m`) sees Metal's pipelines, which have no
//! names: a pipeline of its report is found here by its threads per group
//! and by how many dispatches it had, direct and indirect, and of how many
//! groups (docs/macos.md).

use crate::pipeline::host::HostPipeline;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Default)]
struct Sum {
    threads: [u32; 3],
    direct: u64,
    indirect: u64,
    groups: u64,
}

/// The sums since the start.
static SUMS: Mutex<Option<HashMap<String, Sum>>> = Mutex::new(None);

/// The title's barrier calls: those with buffer entries left for the host
/// (global barriers there), the global barriers in them, and those with
/// texture entries alone.
static BARRIERS: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// A barrier call of the title's goes to the host with this many global and
/// texture barriers.
#[inline]
pub(crate) fn barrier(globals: usize, textures: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    if path().is_none() {
        return;
    }
    if globals > 0 {
        BARRIERS[0].fetch_add(1, Relaxed);
        BARRIERS[1].fetch_add(globals as u64, Relaxed);
    } else if textures > 0 {
        BARRIERS[2].fetch_add(1, Relaxed);
    }
}

fn path() -> Option<&'static std::path::Path> {
    static PATH: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("LARP_DISPATCH_STATS").filter(|p| !p.is_empty()).map(Into::into)).as_deref()
}

/// A dispatch of `p` goes to the host: of `groups`, or indirect (None).
#[inline]
pub(crate) fn note(p: &HostPipeline, groups: Option<[u32; 3]>) {
    if path().is_none() {
        return;
    }
    let mut sums = SUMS.lock().unwrap_or_else(|e| e.into_inner());
    let sum = sums.get_or_insert_with(HashMap::new).entry(p.name.clone()).or_default();
    if let Some(threads) = p.stages.first().and_then(|stage| stage.translated().threads) {
        sum.threads = threads;
    }
    match groups {
        Some(groups) => {
            sum.direct += 1;
            sum.groups += groups.iter().map(|&n| u64::from(n)).product::<u64>();
        }
        None => sum.indirect += 1,
    }
}

/// The title presented frame `frame`.
pub(crate) fn present(frame: u64) {
    let Some(path) = path() else { return };
    if frame % 64 != 0 {
        return;
    }
    let barriers = BARRIERS.each_ref().map(|b| b.load(std::sync::atomic::Ordering::Relaxed));
    let mut text = format!(
        "dispatches by host pipeline in the {frame} frames so far: threads per group, direct, indirect, groups of the \
         direct ones in all, name (the title's barrier calls so far: {} with global barriers, {} of those in them, {} \
         with texture barriers alone)\n",
        barriers[0], barriers[1], barriers[2],
    );
    {
        let sums = SUMS.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows: Vec<_> = sums.iter().flatten().collect();
        rows.sort_by_key(|(_, sum)| std::cmp::Reverse(sum.direct + sum.indirect));
        for (name, sum) in rows {
            let [x, y, z] = sum.threads;
            text.push_str(&format!("{x}x{y}x{z}\t{}\t{}\t{}\t{name}\n", sum.direct, sum.indirect, sum.groups));
        }
    }
    if let Err(e) = std::fs::write(path, text) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!(error = %e, "LARP_DISPATCH_STATS: the file cannot be written"));
    }
}

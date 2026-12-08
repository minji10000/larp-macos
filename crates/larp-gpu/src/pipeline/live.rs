//! A running title's pipelines, listed and skipped from a file:
//! `LARP_PIPELINES_FILE=<file>`. The file is read twice a second, so a scene
//! that takes minutes to reach can be looked into in one visit: which
//! programs draw it, and what it looks like without one of them.
//!
//! One setting a line, `#` starts a comment:
//!
//! ```text
//! skip <hash>[,<hash>...]   draws and dispatches of pipelines with a
//!                           program of these hashes are dropped, as
//!                           `LARP_SKIP_PIPELINES` drops them (16 digits,
//!                           as the layer prints hashes); every `skip`
//!                           line counts, and a file without one skips
//!                           nothing
//! list <tag>                when the tag is another than last time: the
//!                           pipelines the title binds in the next second
//!                           are logged, in the order of their first bind
//! order <hash>[,...] | all  a wait of the layer's behind every dispatch
//!                           of a compute program of these hashes, or of
//!                           every one: what follows on the list starts
//!                           when the dispatch has ended
//! rays <family> traced|miss|auto
//!                           the rays of one of the families of
//!                           `crate::shader_replace::TRACE_FAMILIES` are
//!                           traced, all miss, or are as `LARP_RT_MISS`
//!                           has them, from the next dispatch on (where
//!                           both forms of the trace programs are made:
//!                           `rays_switch_live`); applied when the file's
//!                           `rays` lines change, and what the settings
//!                           menu switches is switched the same way
//! queues <tag>              when the tag is another than last time: the
//!                           host queues and the swap chain are made
//!                           again at the next present, as they are when
//!                           the system stops listening to a queue
//!                           (`crate::host`, `renew`): to see that the
//!                           title goes on across the change
//! ```
//!
//! A listing's lines: how often the pipeline was bound in that second,
//! whether it has a host pipeline (without one its draws are dropped), and
//! each of its programs' stage, hash and the title's name for it.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use super::Shader;

/// Whether the file names any hash to skip: the one thing a draw asks.
static ANY: AtomicBool = AtomicBool::new(false);
static SKIP: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Whether the file orders any dispatch, whether it orders all of them, and
/// the hashes it names.
static ANY_ORDER: AtomicBool = AtomicBool::new(false);
static ALL_ORDER: AtomicBool = AtomicBool::new(false);
static ORDER: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Whether a listing is being taken, and what it has so far.
static LISTING: AtomicBool = AtomicBool::new(false);
static LISTED: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

struct Entry {
    pipeline: usize,
    binds: u32,
    shaders: Vec<Arc<Shader>>,
    host: bool,
}

/// What the file's text says.
#[derive(Debug, Default, PartialEq)]
struct Said {
    skip: Vec<String>,
    tag: Option<String>,
    /// The hashes whose dispatches are waited for; `all`: every dispatch.
    order: Vec<String>,
    all: bool,
    /// Families of rays and what is asked of each (`Some(true)`: all miss).
    rays: Vec<(String, Option<bool>)>,
    /// The tag of the last `queues` line.
    queues: Option<String>,
}

fn read(text: &str) -> Said {
    let mut said = Said::default();
    let hashes = |words: std::str::SplitWhitespace<'_>| -> Vec<String> {
        words
            .flat_map(|w| w.split(','))
            .filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_ascii_lowercase)
            .collect()
    };
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default();
        let mut words = line.split_whitespace();
        match words.next().map(str::to_ascii_lowercase).as_deref() {
            Some("skip") => said.skip.extend(hashes(words)),
            Some("order") => {
                said.all |= words.clone().any(|w| w.eq_ignore_ascii_case("all"));
                said.order.extend(hashes(words));
            }
            Some("list") => {
                if let Some(new) = words.next() {
                    said.tag = Some(new.to_owned());
                }
            }
            Some("queues") => {
                if let Some(new) = words.next() {
                    said.queues = Some(new.to_owned());
                }
            }
            Some("rays") => {
                let to = |word: &str| match word.to_ascii_lowercase().as_str() {
                    "traced" => Some(Some(false)),
                    "miss" => Some(Some(true)),
                    "auto" => Some(None),
                    _ => None,
                };
                if let (Some(family), Some(to)) = (words.next(), words.next().and_then(to)) {
                    said.rays.push((family.to_ascii_lowercase(), to));
                }
            }
            _ => {}
        }
    }
    said
}

/// The title's name of a program (`PS_<name>_<hash>_Wrapped`), as its
/// container holds it.
pub(super) fn program_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)?;
    let start = container[..end].iter().rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_')).map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

/// Starts the thread that reads `LARP_PIPELINES_FILE`, if it names a file.
pub(crate) fn start() {
    let Some(file) = std::env::var_os("LARP_PIPELINES_FILE").filter(|f| !f.is_empty()) else { return };
    let path = std::path::PathBuf::from(file);
    tracing::info!(file = %path.display(), "pipelines: listed and skipped as a file says, read twice a second (LARP_PIPELINES_FILE)");
    let follow = move || {
        let mut last_tag: Option<String> = None;
        let mut last_rays = Vec::new();
        let mut last_queues: Option<String> = None;
        let mut first = true;
        loop {
            let text = std::fs::read(&path).unwrap_or_default();
            let Said { skip, tag, order, all, rays, queues } = read(&String::from_utf8_lossy(&text));
            // (As with a listing: what the file holds at the start asks for nothing.)
            if queues != last_queues && !first && let Some(tag) = &queues {
                tracing::info!(tag, "pipelines: new host queues asked for, from the file");
                crate::host::ask_new_queues();
            }
            last_queues = queues;
            if rays != last_rays {
                for (family, to) in &rays {
                    crate::shader_replace::set_trace_family(family, *to);
                }
                last_rays = rays;
            }
            {
                let mut now = SKIP.lock().unwrap_or_else(|e| e.into_inner());
                if *now != skip {
                    tracing::info!(?skip, "pipelines: skipped from the file");
                    ANY.store(!skip.is_empty(), Relaxed);
                    *now = skip;
                }
            }
            {
                let mut now = ORDER.lock().unwrap_or_else(|e| e.into_inner());
                if *now != order || ALL_ORDER.load(Relaxed) != all {
                    tracing::info!(all, programs = order.len(), "pipelines: dispatches waited for, from the file");
                    ANY_ORDER.store(all || !order.is_empty(), Relaxed);
                    ALL_ORDER.store(all, Relaxed);
                    *now = order;
                }
            }
            // (What the file holds when the run starts asks for no listing.)
            if tag != last_tag && !first && let Some(tag) = &tag {
                list(tag);
            }
            last_tag = tag;
            first = false;
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    };
    if let Err(e) = std::thread::Builder::new().name("larp-pipelines".into()).spawn(follow) {
        tracing::warn!(error = %e, "pipelines: no thread to read their file");
    }
}

/// Takes a listing for a second and logs it.
fn list(tag: &str) {
    LISTED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    LISTING.store(true, Relaxed);
    std::thread::sleep(std::time::Duration::from_secs(1));
    LISTING.store(false, Relaxed);
    let listed = std::mem::take(&mut *LISTED.lock().unwrap_or_else(|e| e.into_inner()));
    tracing::info!(tag, pipelines = listed.len(), "pipeline list: bound in one second, by first bind");
    for e in &listed {
        let programs: Vec<String> = e
            .shaders
            .iter()
            .map(|s| format!("{} {} {}", s.stage, s.hash, program_name(&s.container).unwrap_or("?")))
            .collect();
        tracing::info!(
            "pipeline list {tag}: {} binds, host pipeline {}: {}",
            e.binds,
            if e.host { "yes" } else { "NONE" },
            programs.join(" + ")
        );
    }
    tracing::info!(tag, "pipeline list: end");
}

/// Whether the file says to skip a pipeline of these programs.
pub(super) fn skipped(shaders: &[Arc<Shader>]) -> bool {
    if !ANY.load(Relaxed) {
        return false;
    }
    let skip = SKIP.lock().unwrap_or_else(|e| e.into_inner());
    shaders.iter().any(|s| skip.contains(&s.hash))
}

/// Whether the file says that what follows a dispatch of these programs
/// waits for it.
pub(super) fn ordered(shaders: &[Arc<Shader>]) -> bool {
    if !ANY_ORDER.load(Relaxed) {
        return false;
    }
    if ALL_ORDER.load(Relaxed) {
        return true;
    }
    let order = ORDER.lock().unwrap_or_else(|e| e.into_inner());
    shaders.iter().any(|s| order.contains(&s.hash))
}

/// A list binds the pipeline at `pipeline`, of these programs; `host`:
/// whether it has a host pipeline. Counted while a listing is taken.
pub(super) fn bound(pipeline: usize, shaders: &[Arc<Shader>], host: impl FnOnce() -> bool) {
    if !LISTING.load(Relaxed) {
        return;
    }
    let mut listed = LISTED.lock().unwrap_or_else(|e| e.into_inner());
    match listed.iter_mut().find(|e| e.pipeline == pipeline) {
        Some(e) => e.binds += 1,
        None => listed.push(Entry { pipeline, binds: 1, shaders: shaders.to_vec(), host: host() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_names_hashes_to_skip_and_a_listing() {
        assert_eq!(read(""), Said::default());
        let said = read("skip 34FB51B8A0312E82, 6fad2980c2774c90\nskip nothex,123\n# list 9\nlist 2 # again\nskip a7cfe758751c20aa\n");
        assert_eq!(said.skip, ["34fb51b8a0312e82", "6fad2980c2774c90", "a7cfe758751c20aa"]);
        assert_eq!(said.tag.as_deref(), Some("2"));
        assert!(said.order.is_empty() && !said.all);
        assert_eq!(read("skip\nlist\nother 1\norder"), Said::default());
    }

    #[test]
    fn the_file_asks_for_new_host_queues_by_a_tag() {
        assert_eq!(read("skip 34fb51b8a0312e82").queues, None);
        assert_eq!(read("queues 1\n").queues.as_deref(), Some("1"));
        assert_eq!(read("queues 1\nQueues again # the last one counts\n").queues.as_deref(), Some("again"));
        assert_eq!(read("queues\n# queues 2\n").queues, None);
    }

    #[test]
    fn the_file_switches_families_of_rays() {
        let said = read("rays probes miss\nrays Sun_Shadows TRACED # the tiles\nrays laser_shadows auto\nrays gathers\nrays others off\n");
        assert_eq!(
            said.rays,
            vec![("probes".to_owned(), Some(true)), ("sun_shadows".to_owned(), Some(false)), ("laser_shadows".to_owned(), None)]
        );
        assert!(read("skip 0123456789abcdef").rays.is_empty());
    }

    #[test]
    fn the_file_names_dispatches_to_wait_for() {
        let said = read("order d511f57ab09c0a90,214CAE4F6E1EF745\norder e622b718b6d9b057 # the average\n");
        assert_eq!(said.order, ["d511f57ab09c0a90", "214cae4f6e1ef745", "e622b718b6d9b057"]);
        assert!(!said.all);
        let said = read("order ALL\n");
        assert!(said.all && said.order.is_empty());
    }

    #[test]
    fn a_program_is_named_as_its_container_names_it() {
        let mut c = vec![0u8, 1, 2];
        c.extend_from_slice(b"\0CS_UpdateHistory_e877ef6e_Wrapped\0rest");
        assert_eq!(program_name(&c), Some("CS_UpdateHistory_e877ef6e"));
        assert_eq!(program_name(b"no name here"), None);
    }
}

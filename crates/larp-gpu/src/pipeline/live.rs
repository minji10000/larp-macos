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

/// Whether a listing is being taken, and what it has so far.
static LISTING: AtomicBool = AtomicBool::new(false);
static LISTED: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

struct Entry {
    pipeline: usize,
    binds: u32,
    shaders: Vec<Arc<Shader>>,
    host: bool,
}

/// What the file's text says: the hashes to skip and the listing's tag.
fn read(text: &str) -> (Vec<String>, Option<String>) {
    let (mut skip, mut tag) = (Vec::new(), None);
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default();
        let mut words = line.split_whitespace();
        match words.next().map(str::to_ascii_lowercase).as_deref() {
            Some("skip") => skip.extend(
                words
                    .flat_map(|w| w.split(','))
                    .filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                    .map(str::to_ascii_lowercase),
            ),
            Some("list") => {
                if let Some(new) = words.next() {
                    tag = Some(new.to_owned());
                }
            }
            _ => {}
        }
    }
    (skip, tag)
}

/// The title's name of a program (`PS_<name>_<hash>_Wrapped`), as its
/// container holds it.
fn program_name(container: &[u8]) -> Option<&str> {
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
        let mut first = true;
        loop {
            let text = std::fs::read(&path).unwrap_or_default();
            let (skip, tag) = read(&String::from_utf8_lossy(&text));
            {
                let mut now = SKIP.lock().unwrap_or_else(|e| e.into_inner());
                if *now != skip {
                    tracing::info!(?skip, "pipelines: skipped from the file");
                    ANY.store(!skip.is_empty(), Relaxed);
                    *now = skip;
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
        assert_eq!(read(""), (vec![], None));
        let (skip, tag) = read("skip 34FB51B8A0312E82, 6fad2980c2774c90\nskip nothex,123\n# list 9\nlist 2 # again\nskip a7cfe758751c20aa\n");
        assert_eq!(skip, ["34fb51b8a0312e82", "6fad2980c2774c90", "a7cfe758751c20aa"]);
        assert_eq!(tag.as_deref(), Some("2"));
        assert_eq!(read("skip\nlist\nother 1"), (vec![], None));
    }

    #[test]
    fn a_program_is_named_as_its_container_names_it() {
        let mut c = vec![0u8, 1, 2];
        c.extend_from_slice(b"\0CS_UpdateHistory_e877ef6e_Wrapped\0rest");
        assert_eq!(program_name(&c), Some("CS_UpdateHistory_e877ef6e"));
        assert_eq!(program_name(b"no name here"), None);
    }
}

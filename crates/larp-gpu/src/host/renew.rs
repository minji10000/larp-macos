//! The host queues as a set that can be made again, and what says that it
//! must be.
//!
//! Under Apple's D3DMetal (a Mac, docs/macos.md 7.1) macOS ends a command
//! buffer in which the card faults or cannot be stopped, and after some of
//! those it answers everything the queue is given with
//! `kIOGPUCommandBufferCallbackErrorSubmissionsIgnored`: nothing runs any
//! more, presents included, while the queue's fences still come and the
//! device is not removed. The title then goes on at its full frame rate
//! with a picture that never changes. VIctory-macOS found that the state is
//! the queue's and not the device's (its `victory-gpu/src/host.rs`, `Mark`
//! and `replace_queue`, GPL-3.0-or-later: "A new queue on the same device
//! runs work again, and so does a new swap chain for the same window on the
//! new queue"), and this is that remedy for this layer's three queues.
//!
//! What shows that a queue runs work is its pulse ([`Pulse`]): at every
//! present each queue is given a list that copies a number from upload
//! memory to read-back memory, and a signal of a fence of the pulse's own
//! behind it. A signal that has come with its number not copied is a beat
//! the queue did not run. One such beat is a command buffer the system
//! ended (the queue goes on); [`MISSES`] in a row is a queue that runs
//! nothing, and [`super::Host::renew_queues`] then makes all three again,
//! and the swap chain with them.
//!
//! The other way such a run ended is a wait that stands: a fence the layer
//! waits for with no end never comes, no frame is begun any more, and
//! twenty seconds on the title's own watchdog ends it. A wait for the card
//! that has lasted [`OVERDUE_MS`] is therefore ended from the waiting
//! thread, which signals the fence itself ([`Overdue`]), and new queues are
//! asked for; until they are made every such wait ends at once, so that
//! the frame gets to its present.
//!
//! A set once made is never let go: every use of a queue is a reference
//! into the set it was taken from ([`Queues`]'s `Index`), and a queue the
//! system no longer listens to costs nothing to keep.

use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

/// The copy queue's place in [`Queues`], behind `crate::queues::GRAPHICS`
/// and `COMPUTE`.
pub(super) const COPY: usize = 2;
pub(super) const QUEUES: usize = 3;
const NAMES: [&str; QUEUES] = ["graphics", "compute", "copy"];

/// Beats in a row a queue did not run before it is taken for one the system
/// ignores. A command buffer ended by a fault costs one beat, and those
/// discarded with it (`InnocentVictim`) the same one.
pub(super) const MISSES: u32 = 3;

/// The most sets made in a run: a card that faults this often is not helped
/// by another queue.
const MOST: u32 = 256;

/// Renewals in a row, each needed again within [`SOON`] of the one before,
/// after which no more are made: new queues do not run work either.
const FUTILE: u32 = 4;
const SOON: std::time::Duration = std::time::Duration::from_secs(2);

/// The host's queues, by `crate::queues::GRAPHICS`, `COMPUTE` and [`COPY`].
pub(super) struct Queues {
    now: AtomicPtr<[ID3D12CommandQueue; QUEUES]>,
    made: AtomicU32,
}

impl Queues {
    pub(super) fn new(set: [ID3D12CommandQueue; QUEUES]) -> Queues {
        Queues { now: AtomicPtr::new(Box::into_raw(Box::new(set))), made: AtomicU32::new(1) }
    }

    /// Another set in place of the current one, which is kept (a use of a
    /// queue may still hold a reference into it). The sets made so far.
    pub(super) fn replace(&self, set: [ID3D12CommandQueue; QUEUES]) -> u32 {
        self.now.store(Box::into_raw(Box::new(set)), Ordering::Release);
        self.made.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The sets made so far, the first among them.
    pub(super) fn made(&self) -> u32 {
        self.made.load(Ordering::Relaxed)
    }
}

impl std::ops::Index<usize> for Queues {
    type Output = ID3D12CommandQueue;

    fn index(&self, queue: usize) -> &ID3D12CommandQueue {
        // SAFETY: a set is a leaked box, never freed and never written
        // after it was made.
        unsafe { &(*self.now.load(Ordering::Acquire))[queue] }
    }
}

/// A set of queues as the host makes its first: the direct queue is
/// `graphics` where the caller has one already (a proxy's), else made here.
pub(super) fn make(device: &ID3D12Device, graphics: Option<ID3D12CommandQueue>) -> windows::core::Result<[ID3D12CommandQueue; QUEUES]> {
    let of = |kind: D3D12_COMMAND_LIST_TYPE| -> windows::core::Result<ID3D12CommandQueue> {
        // SAFETY: plain object creation.
        unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }) }
    };
    let graphics = match graphics {
        Some(queue) => queue,
        None => of(D3D12_COMMAND_LIST_TYPE_DIRECT)?,
    };
    Ok([graphics, of(crate::queues::COMPUTE_TYPE)?, of(D3D12_COMMAND_LIST_TYPE_COPY)?])
}

/// Whether queues the system ignores are made again: under Wine on macOS,
/// unless `LARP_QUEUES_RENEW=0` (the pulse is then not sent either).
pub(super) fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| {
        let asked = std::env::var("LARP_QUEUES_RENEW").ok();
        let wanted = match asked.as_deref() {
            Some("0") => false,
            Some("1") => true,
            _ => larp_core::host::on_macos(),
        };
        if wanted {
            tracing::info!(
                "host queues: each is given a mark at every present, and all are made again when one runs nothing more \
                 (macOS stops listening to a queue after GPU errors; LARP_QUEUES_RENEW=0 leaves them)"
            );
        }
        wanted
    })
}

/// New queues were asked for by hand (`LARP_PIPELINES_FILE`, `queues <tag>`).
static ASKED: AtomicBool = AtomicBool::new(false);

/// Asks for new host queues at the next present, whatever their pulse says:
/// to see that a title goes on across the change.
pub(crate) fn ask() {
    ASKED.store(true, Ordering::Release);
}

pub(super) fn asked() -> bool {
    ASKED.swap(false, Ordering::AcqRel)
}

/// A wait for the card with no end that has lasted this long is taken for
/// one that will never end. Below the twenty seconds after which the
/// title's watchdog ends a run that begins no frame (as the title measured
/// here does), and far above any work the card is given: a frame is tens of
/// milliseconds, a submission while the world loads a second or two.
pub(super) const OVERDUE_MS: u128 = 12_000;

/// What the waits for the card know of a fence that did not come: the
/// process's is [`OVERDUE`].
pub(super) struct Overdue {
    /// A fence did not come, and the queues have not been made again since.
    stuck: AtomicBool,
    /// New queues are to be made for it.
    asked: AtomicBool,
}

pub(super) static OVERDUE: Overdue = Overdue::new();

impl Overdue {
    pub(super) const fn new() -> Overdue {
        Overdue { stuck: AtomicBool::new(false), asked: AtomicBool::new(false) }
    }

    /// Whether a wait with no end that has lasted `waited_ms` for a fence
    /// that has not come is to end now, the waiting thread signalling the
    /// fence itself: once it has lasted `after_ms`, and at once while an
    /// earlier wait ended so and the queues are not made again yet. `true`
    /// inside if this is the wait that found it.
    pub(super) fn ends(&self, waited_ms: u128, after_ms: u128) -> Option<bool> {
        if self.stuck.load(Ordering::Acquire) {
            return Some(false);
        }
        if waited_ms < after_ms {
            return None;
        }
        self.asked.store(true, Ordering::Release);
        Some(!self.stuck.swap(true, Ordering::AcqRel))
    }

    /// Whether new queues were asked for by a wait, once.
    pub(super) fn asked(&self) -> bool {
        self.asked.swap(false, Ordering::AcqRel)
    }

    /// The queues were made again: waits wait again.
    pub(super) fn renewed(&self) {
        self.stuck.store(false, Ordering::Release);
    }
}

/// The bytes between two queues' numbers in the pulse's buffers.
const APART: u64 = 64;

struct Beats {
    /// The number of the last beat sent.
    sent: u64,
    /// Per queue: the beat whose signal had come at the last look, and the
    /// beats in a row found not run.
    looked: [u64; QUEUES],
    missed: [u32; QUEUES],
    /// Beats found not run in all, for the log.
    lost: u64,
    /// When the queues were last made again, and the renewals in a row that
    /// were each needed [`SOON`] after the one before.
    renewed: Option<Instant>,
    futile: u32,
    given_up: bool,
    /// What the looks and the sends took since the last line about them.
    took: [std::time::Duration; 2],
}

/// What shows that each queue runs work (the module's text).
pub(super) struct Pulse {
    lists: [ID3D12GraphicsCommandList; QUEUES],
    _allocators: [ID3D12CommandAllocator; QUEUES],
    fences: [ID3D12Fence; QUEUES],
    _numbers: ID3D12Resource,
    /// The upload buffer, mapped: a queue's number is at `APART` times its
    /// place.
    numbers_at: *mut u8,
    seen: ID3D12Resource,
    beats: Mutex<Beats>,
}

// SAFETY: D3D12 objects are free-threaded; the mapped upload memory is
// written under `beats` only.
unsafe impl Send for Pulse {}
// SAFETY: as above.
unsafe impl Sync for Pulse {}

/// What a look at the pulse found.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Verdict {
    /// Every queue ran its last beat, or missed fewer than [`MISSES`].
    Runs,
    /// This queue ran none of its last [`MISSES`] beats.
    Ignored(usize),
}

impl Pulse {
    pub(super) fn new(device: &ID3D12Device) -> windows::core::Result<Pulse> {
        let buffer = |heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> windows::core::Result<ID3D12Resource> {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: APART * QUEUES as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain creation of a small buffer.
            unsafe {
                device.CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    state,
                    None,
                    &mut made,
                )
            }?;
            made.ok_or_else(windows::core::Error::empty)
        };
        let numbers = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ)?;
        let seen = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST)?;
        let mut numbers_at = std::ptr::null_mut();
        // SAFETY: a live upload buffer, mapped whole and for good.
        unsafe { numbers.Map(0, None, Some(&mut numbers_at)) }?;
        // A list for each queue, of its kind: the queue's number copied to
        // where it is read back. Upload and read-back buffers stay in their
        // states, so the same closed list runs at every beat.
        let kinds = [D3D12_COMMAND_LIST_TYPE_DIRECT, crate::queues::COMPUTE_TYPE, D3D12_COMMAND_LIST_TYPE_COPY];
        let mut lists = Vec::with_capacity(QUEUES);
        let mut allocators = Vec::with_capacity(QUEUES);
        for (queue, kind) in kinds.into_iter().enumerate() {
            // SAFETY: plain object creation, and a copy between our buffers.
            unsafe {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None)?;
                let at = APART * queue as u64;
                list.CopyBufferRegion(&seen, at, &numbers, at, 8);
                list.Close()?;
                lists.push(list);
                allocators.push(allocator);
            }
        }
        let fence = || -> windows::core::Result<ID3D12Fence> {
            // SAFETY: plain object creation.
            unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }
        };
        let fences = [fence()?, fence()?, fence()?];
        let (Ok(lists), Ok(allocators)) = (lists.try_into(), allocators.try_into()) else {
            return Err(windows::core::Error::empty());
        };
        Ok(Pulse {
            lists,
            _allocators: allocators,
            fences,
            _numbers: numbers,
            numbers_at: numbers_at.cast(),
            seen,
            beats: Mutex::new(Beats {
                sent: 0,
                looked: [0; QUEUES],
                missed: [0; QUEUES],
                lost: 0,
                renewed: None,
                futile: 0,
                given_up: false,
                took: [std::time::Duration::ZERO; 2],
            }),
        })
    }

    /// The numbers the queues' lists copied last.
    fn seen(&self) -> Option<[u64; QUEUES]> {
        let mut at = std::ptr::null_mut();
        let all = D3D12_RANGE { Begin: 0, End: (APART * QUEUES as u64) as usize };
        // SAFETY: our read-back buffer, mapped for the read alone: under
        // D3DMetal a map of read-back memory is when the card's bytes are
        // fetched.
        unsafe {
            self.seen.Map(0, Some(&all), Some(&mut at)).ok()?;
            let at: *const u8 = at.cast();
            let seen = std::array::from_fn(|queue| at.add(APART as usize * queue).cast::<u64>().read_volatile());
            self.seen.Unmap(0, Some(&D3D12_RANGE::default()));
            Some(seen)
        }
    }

    /// Looks at the beats whose signals have come, then sends the next one
    /// to each of `queues`.
    pub(super) fn beat(&self, queues: &Queues) -> Verdict {
        let mut beats = self.beats.lock().unwrap_or_else(|e| e.into_inner());
        let mut verdict = Verdict::Runs;
        let began = Instant::now();
        // The signals first: a number copied after its signal was read here
        // only makes the queue look better than it was asked to be.
        // SAFETY: plain queries.
        let done: [u64; QUEUES] = std::array::from_fn(|queue| unsafe { self.fences[queue].GetCompletedValue() });
        if let Some(seen) = self.seen() {
            for queue in 0..QUEUES {
                // (A device that was removed says `u64::MAX`.)
                if done[queue] == u64::MAX || done[queue] <= beats.looked[queue] {
                    continue;
                }
                beats.looked[queue] = done[queue];
                if missed(done[queue], seen[queue]) {
                    beats.missed[queue] += 1;
                    beats.lost += 1;
                    if beats.missed[queue] >= MISSES && verdict == Verdict::Runs {
                        verdict = Verdict::Ignored(queue);
                    }
                } else {
                    beats.missed[queue] = 0;
                }
            }
        }
        let looked = began.elapsed();
        beats.sent += 1;
        let number = beats.sent;
        for queue in 0..QUEUES {
            // SAFETY: our mapped upload buffer; closed lists and our fences.
            unsafe {
                self.numbers_at.add(APART as usize * queue).cast::<u64>().write_volatile(number);
                let Ok(list) = self.lists[queue].cast::<ID3D12CommandList>() else { continue };
                queues[queue].ExecuteCommandLists(&[Some(list)]);
                let _ = queues[queue].Signal(&self.fences[queue], number);
            }
        }
        beats.took[0] += looked;
        beats.took[1] += began.elapsed() - looked;
        const EVERY: u64 = 1024;
        if number.is_multiple_of(EVERY) {
            let [look, send] = std::mem::take(&mut beats.took).map(|took| took.as_micros() as u64 / EVERY);
            tracing::debug!(beats = number, lost = beats.lost, look_us = look, send_us = send, "host queues: the pulse, and what a beat took");
        }
        verdict
    }

    /// Whether queues found ignored are to be made again, and what the log
    /// is to say if not (once): not after [`FUTILE`] renewals in a row that
    /// each lasted no longer than [`SOON`], nor past [`MOST`] sets.
    pub(super) fn renewal_allowed(&self, made: u32) -> bool {
        let mut beats = self.beats.lock().unwrap_or_else(|e| e.into_inner());
        if beats.given_up {
            return false;
        }
        let soon = beats.renewed.is_some_and(|at| at.elapsed() < SOON);
        beats.futile = if soon { beats.futile + 1 } else { 0 };
        if beats.futile >= FUTILE || made >= MOST {
            beats.given_up = true;
            tracing::error!(
                sets = made,
                in_a_row = beats.futile,
                "host queues: new ones do not run work either (or too many were made): no more are made, \
                 and what the title draws from here on may not be shown"
            );
            return false;
        }
        true
    }

    /// After the queues were made again: the beats sent to the old ones
    /// count for nothing, and those in the air are let land.
    pub(super) fn renewed(&self) -> u64 {
        let mut beats = self.beats.lock().unwrap_or_else(|e| e.into_inner());
        beats.looked = [beats.sent; QUEUES];
        beats.missed = [0; QUEUES];
        beats.renewed = Some(Instant::now());
        beats.lost
    }

    /// For the log: a queue's name.
    pub(super) fn name(queue: usize) -> &'static str {
        NAMES.get(queue).copied().unwrap_or("?")
    }
}

/// Whether a beat whose signal has come (`done`: the highest such) was not
/// run: the number copied last (`seen`) is an earlier beat's. (A list that
/// ran copied the number of its own beat or of a later one: the number is
/// written before the list is sent, and lists run in the order sent.)
fn missed(done: u64, seen: u64) -> bool {
    seen < done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beat_is_missed_when_its_number_was_not_copied() {
        assert!(!missed(7, 7), "the beat's own number");
        assert!(!missed(7, 9), "a later beat's number, written before the list ran");
        assert!(missed(7, 6), "the number of the beat before: the list did not run");
        assert!(missed(1, 0), "nothing copied yet");
    }

    /// Waits until `queues` have run all they were given: nothing of a
    /// test's is let go while the card may still use it.
    fn drained(device: &ID3D12Device, queues: &Queues) {
        for queue in 0..QUEUES {
            // SAFETY: plain object creation, a signal behind the queue's work and queries.
            unsafe {
                let end: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                queues[queue].Signal(&end, 1).unwrap();
                let began = Instant::now();
                while end.GetCompletedValue() < 1 {
                    assert!(began.elapsed().as_secs() < 20, "the {} queue runs dry", Pulse::name(queue));
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }
    }

    /// On the host: each queue runs its beats, a new set of queues runs
    /// them as well, and the old set is still there for a use that holds it.
    #[test]
    fn every_queue_runs_its_beats_and_so_does_a_new_set() {
        let Some(host) = crate::host::host() else {
            return; // no host GPU here
        };
        let pulse = Pulse::new(&host.device).expect("the pulse");
        let queues = Queues::new(make(&host.device, None).expect("queues"));
        let landed = |pulse: &Pulse, queues: &Queues| {
            // A beat, the wait for all it sent, and a look.
            assert_eq!(pulse.beat(queues), Verdict::Runs);
            let sent = pulse.beats.lock().unwrap().sent;
            drained(&host.device, queues);
            assert_eq!(pulse.seen(), Some([sent; QUEUES]), "each queue copied its number");
            assert_eq!(pulse.beat(queues), Verdict::Runs);
            assert_eq!(pulse.beats.lock().unwrap().missed, [0; QUEUES]);
            drained(&host.device, queues);
        };
        landed(&pulse, &queues);
        let old = queues[crate::queues::GRAPHICS].clone();
        assert_eq!(queues.replace(make(&host.device, None).expect("queues again")), 2);
        assert_eq!(queues.made(), 2);
        assert!(queues[crate::queues::GRAPHICS] != old, "a new graphics queue");
        pulse.renewed();
        landed(&pulse, &queues);
    }

    /// A queue that signals and copies nothing is found after [`MISSES`]
    /// beats, and not before. A queue whose lists do not run stands in for
    /// one the system ignores: a wait for a fence that has not come is
    /// ahead of everything on it, and the pulse's fence is signalled by
    /// hand, as an ignoring queue signals it.
    #[test]
    fn a_queue_that_copies_nothing_is_found_after_some_beats() {
        let Some(host) = crate::host::host() else {
            return; // no host GPU here
        };
        let pulse = Pulse::new(&host.device).expect("the pulse");
        let queues = Queues::new(make(&host.device, None).expect("queues"));
        // SAFETY: plain object creation; a wait on our own queue.
        let gate: ID3D12Fence = unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        unsafe { queues[crate::queues::COMPUTE].Wait(&gate, 1) }.unwrap();
        // The look of a beat sees the beats before it: the first sees none,
        // each later one a beat more that was not run.
        for beat in 1..=u64::from(MISSES) {
            assert_eq!(pulse.beat(&queues), Verdict::Runs, "at beat {beat}");
            let began = Instant::now();
            // SAFETY: a signal of our fence and plain queries.
            unsafe {
                pulse.fences[crate::queues::COMPUTE].Signal(beat).unwrap();
                while [crate::queues::GRAPHICS, COPY].into_iter().any(|queue| pulse.fences[queue].GetCompletedValue() < beat) {
                    assert!(began.elapsed().as_secs() < 20, "a beat's signals come");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }
        assert_eq!(pulse.beat(&queues), Verdict::Ignored(crate::queues::COMPUTE));
        assert!(pulse.renewal_allowed(1));
        assert_eq!(pulse.renewed(), u64::from(MISSES), "the beats not run");
        // The held queue is let go, and runs what it was given.
        // SAFETY: our fence.
        unsafe { gate.Signal(1) }.unwrap();
        drained(&host.device, &queues);
    }

    #[test]
    fn a_wait_ends_when_overdue_and_at_once_until_the_queues_are_made_again() {
        let overdue = Overdue::new();
        assert_eq!(overdue.ends(0, 100), None);
        assert_eq!(overdue.ends(99, 100), None);
        assert!(!overdue.asked(), "nothing asked for yet");
        assert_eq!(overdue.ends(100, 100), Some(true), "the wait that finds it");
        assert_eq!(overdue.ends(0, 100), Some(false), "the waits after it end at once");
        assert!(overdue.asked(), "new queues are asked for");
        assert!(!overdue.asked(), "once");
        overdue.renewed();
        assert_eq!(overdue.ends(0, 100), None, "with new queues a wait waits again");
    }

    /// Renewals that are each needed again at once are given up after
    /// [`FUTILE`] in a row.
    #[test]
    fn renewals_that_do_not_help_are_given_up() {
        let Some(host) = crate::host::host() else {
            return; // no host GPU here
        };
        let pulse = Pulse::new(&host.device).expect("the pulse");
        for made in 1..=FUTILE {
            assert!(pulse.renewal_allowed(made), "renewal {made}");
            pulse.renewed();
        }
        assert!(!pulse.renewal_allowed(FUTILE + 1), "the one after {FUTILE} that did not last");
        assert!(!pulse.renewal_allowed(FUTILE + 1), "and none after it");
    }
}

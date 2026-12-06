//! The layer's own memory under Wine on macOS: several heaps in place of the
//! process heap.
//!
//! Rust's allocator on Windows is the process heap, and Wine's heap takes one
//! critical section for every allocation, release and resize that its
//! low-fragmentation bins do not serve. The shader translator allocates in its
//! inner loops, so the pipeline workers stood in that lock: sampled during a
//! first start on an M4 Max (CrossOver Wine 11, Rosetta 2), 38 of 64 translator
//! threads were in `RtlEnterCriticalSection` under `RtlAllocateHeap`,
//! `RtlFreeHeap` or `RtlReAllocateHeap`, each worker ran a third of the time,
//! and twelve of them translated 2.3 times what one does (`docs/macos.md`,
//! "A first start").
//!
//! Here a thread allocates from one of [`STRIPES`] heaps picked by its thread
//! id, so two workers seldom share a lock. A block remembers its heap in the
//! 16 bytes before it, and is released or resized there by whichever thread
//! holds it then.
//!
//! Only under Wine on macOS, where it was measured; everywhere else every call
//! goes to mimalloc unchanged (the layer's allocator since upstream's #2100,
//! `main.rs`), which has not been measured under Wine on macOS yet.
//! `LARP_HEAPS` says otherwise on any host: `striped` for the heaps here,
//! `mimalloc`, or `process` for the process heap ([`System`]). The choice is
//! made once, at the first allocation, with calls that allocate nothing.

use mimalloc::MiMalloc;
use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicPtr, AtomicU8, Ordering::Relaxed};

/// The heaps a thread's id picks among: more than the pipeline workers a
/// first start runs (at most 24), whose ids follow one another.
const STRIPES: usize = 32;

/// What a heap block is aligned to on a 64-bit host, and the bytes kept
/// before each block of ours (its heap, and where the heap's block starts).
const HEADER: usize = 16;

const HEAP_ZERO_MEMORY: u32 = 8;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapCreate(options: u32, initial: usize, maximum: usize) -> *mut c_void;
    fn HeapDestroy(heap: *mut c_void) -> i32;
    fn HeapAlloc(heap: *mut c_void, flags: u32, bytes: usize) -> *mut c_void;
    fn HeapReAlloc(heap: *mut c_void, flags: u32, at: *mut c_void, bytes: usize) -> *mut c_void;
    fn HeapFree(heap: *mut c_void, flags: u32, at: *mut c_void) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn GetModuleHandleA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn GetEnvironmentVariableA(name: *const c_char, value: *mut u8, size: u32) -> u32;
}

/// Heaps picked by thread, for [`Heaps`] and for the tests.
pub(crate) struct Striped {
    heaps: [AtomicPtr<c_void>; STRIPES],
}

impl Striped {
    pub(crate) const fn new() -> Self {
        Self { heaps: [const { AtomicPtr::new(std::ptr::null_mut()) }; STRIPES] }
    }

    /// The calling thread's heap, made on its first use. Wine's thread ids
    /// step by four.
    fn heap(&self) -> *mut c_void {
        // SAFETY: reads the thread's own id.
        let stripe = (unsafe { GetCurrentThreadId() } as usize >> 2) % STRIPES;
        let heap = self.heaps[stripe].load(Relaxed);
        if !heap.is_null() {
            return heap;
        }
        // SAFETY: a growable heap of our own, serialized (blocks are released by other threads).
        let made = unsafe { HeapCreate(0, 0, 0) };
        if made.is_null() {
            return made;
        }
        match self.heaps[stripe].compare_exchange(std::ptr::null_mut(), made, Relaxed, Relaxed) {
            Ok(_) => made,
            Err(first) => {
                // SAFETY: nothing was allocated from the heap that lost.
                unsafe { HeapDestroy(made) };
                first
            }
        }
    }

    /// A block of `layout`, its header written; null where the heap has none.
    ///
    /// # Safety
    /// As [`GlobalAlloc::alloc`].
    pub(crate) unsafe fn alloc(&self, layout: Layout, zeroed: bool) -> *mut u8 {
        let heap = self.heap();
        if heap.is_null() {
            return std::ptr::null_mut();
        }
        // A heap block is aligned to 16: a block of ours follows its header at once, or,
        // where the layout asks for more, at the first such place after the header.
        let extra = if layout.align() <= HEADER { HEADER } else { HEADER + layout.align() };
        let Some(bytes) = layout.size().checked_add(extra) else {
            return std::ptr::null_mut();
        };
        // SAFETY: a heap of ours.
        let raw = unsafe { HeapAlloc(heap, if zeroed { HEAP_ZERO_MEMORY } else { 0 }, bytes) }.cast::<u8>();
        if raw.is_null() {
            return raw;
        }
        let at = if layout.align() <= HEADER {
            // SAFETY: inside the block, which has `HEADER` bytes more than the layout.
            unsafe { raw.add(HEADER) }
        } else {
            let past = raw as usize + HEADER;
            let aligned = (past + layout.align() - 1) & !(layout.align() - 1);
            // SAFETY: at most `HEADER + align - 1` bytes in, with the layout's size left after it.
            unsafe { raw.add(aligned - raw as usize) }
        };
        // SAFETY: the 16 bytes before `at` lie in the block and are aligned to 8.
        unsafe { head(at).write([heap as usize, raw as usize]) };
        at
    }

    /// Releases a block [`Self::alloc`] or [`Self::realloc`] gave.
    ///
    /// # Safety
    /// As [`GlobalAlloc::dealloc`].
    pub(crate) unsafe fn dealloc(&self, at: *mut u8) {
        // SAFETY: a block of ours has its header before it.
        let [heap, raw] = unsafe { head(at).read() };
        // SAFETY: the heap the block came from, and where its heap block starts.
        unsafe { HeapFree(heap as *mut c_void, 0, raw as *mut c_void) };
    }

    /// Resizes a block in its own heap; null (the block untouched) where the heap cannot.
    ///
    /// # Safety
    /// As [`GlobalAlloc::realloc`].
    pub(crate) unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if layout.align() > HEADER {
            // (the heap would move the block without keeping where it stands in its alignment)
            // SAFETY: the caller's contract; `size` with this alignment is a valid layout.
            let moved = unsafe { self.alloc(Layout::from_size_align_unchecked(size, layout.align()), false) };
            if !moved.is_null() {
                // SAFETY: two blocks apart, both at least this long.
                unsafe { std::ptr::copy_nonoverlapping(at, moved, layout.size().min(size)) };
                // SAFETY: the old block, ours.
                unsafe { self.dealloc(at) };
            }
            return moved;
        }
        // SAFETY: a block of ours has its header before it.
        let [heap, raw] = unsafe { head(at).read() };
        let Some(bytes) = size.checked_add(HEADER) else {
            return std::ptr::null_mut();
        };
        // SAFETY: the block's own heap; the header moves with the block's first bytes.
        let moved = unsafe { HeapReAlloc(heap as *mut c_void, 0, raw as *mut c_void, bytes) }.cast::<u8>();
        if moved.is_null() {
            return moved;
        }
        // SAFETY: inside the resized block.
        let at = unsafe { moved.add(HEADER) };
        // SAFETY: the header's place in the block.
        unsafe { head(at).write([heap, moved as usize]) };
        at
    }
}

/// Where the header of the block at `at` lies.
///
/// # Safety
/// `at` is a block of [`Striped`].
unsafe fn head(at: *mut u8) -> *mut [usize; 2] {
    // SAFETY: the caller's contract.
    unsafe { at.sub(HEADER) }.cast()
}

const UNDECIDED: u8 = 0;
const PROCESS: u8 = 1;
const STRIPED: u8 = 2;
const MIMALLOC: u8 = 3;

/// The allocator of the layer: [`Striped`] under Wine on macOS, mimalloc
/// everywhere else.
pub(crate) struct Heaps {
    mode: AtomicU8,
    striped: Striped,
}

impl Heaps {
    pub(crate) const fn new() -> Self {
        Self { mode: AtomicU8::new(UNDECIDED), striped: Striped::new() }
    }

    /// Where blocks come from ([`STRIPED`], [`MIMALLOC`] or [`PROCESS`]):
    /// decided at the first call, before any block exists, and the same in
    /// every thread that decides at once.
    fn mode(&self) -> u8 {
        match self.mode.load(Relaxed) {
            UNDECIDED => {
                let mode = choose();
                self.mode.store(mode, Relaxed);
                mode
            }
            mode => mode,
        }
    }

    /// Whether the layer's blocks come from heaps of their own.
    pub(crate) fn are_striped(&self) -> bool {
        self.mode.load(Relaxed) == STRIPED
    }
}

/// `LARP_HEAPS` where it says (`process`, `striped`, `mimalloc`), else
/// [`STRIPED`] under Wine on macOS and [`MIMALLOC`] on every other host.
/// Nothing here allocates.
fn choose() -> u8 {
    let mut value = [0u8; 16];
    // SAFETY: a buffer of the size given.
    let n = unsafe { GetEnvironmentVariableA(c"LARP_HEAPS".as_ptr(), value.as_mut_ptr(), value.len() as u32) } as usize;
    match named(value.get(..n).unwrap_or(&[])) {
        UNDECIDED => {}
        mode => return mode,
    }
    if on_macos() { STRIPED } else { MIMALLOC }
}

/// What a value of `LARP_HEAPS` names; [`UNDECIDED`] for any other.
fn named(value: &[u8]) -> u8 {
    let v = value.trim_ascii();
    if v.eq_ignore_ascii_case(b"process") || v == b"0" {
        PROCESS
    } else if v.eq_ignore_ascii_case(b"striped") || v == b"1" {
        STRIPED
    } else if v.eq_ignore_ascii_case(b"mimalloc") {
        MIMALLOC
    } else {
        UNDECIDED
    }
}

/// Whether the host is Wine on macOS. Nothing here allocates.
fn on_macos() -> bool {
    // SAFETY: ntdll is loaded in every process; the export is Wine's
    // (`larp_core::host` reads it the same way), and its strings are static.
    unsafe {
        let host = GetProcAddress(GetModuleHandleA(c"ntdll.dll".as_ptr()), c"wine_get_host_version".as_ptr());
        if host.is_null() {
            return false;
        }
        let host: unsafe extern "C" fn(*mut *const c_char, *mut *const c_char) = std::mem::transmute(host);
        let (mut system, mut release) = (std::ptr::null(), std::ptr::null());
        host(&mut system, &mut release);
        !system.is_null() && std::ffi::CStr::from_ptr(system).to_bytes() == b"Darwin"
    }
}

// SAFETY: every block comes from, and goes back to, one allocator: the choice
// between them is made before the first block and never changes.
unsafe impl GlobalAlloc for Heaps {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe {
            match self.mode() {
                STRIPED => self.striped.alloc(layout, false),
                PROCESS => System.alloc(layout),
                _ => MiMalloc.alloc(layout),
            }
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe {
            match self.mode() {
                STRIPED => self.striped.alloc(layout, true),
                PROCESS => System.alloc_zeroed(layout),
                _ => MiMalloc.alloc_zeroed(layout),
            }
        }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, passed on.
        unsafe {
            match self.mode() {
                STRIPED => self.striped.dealloc(at),
                PROCESS => System.dealloc(at, layout),
                _ => MiMalloc.dealloc(at, layout),
            }
        }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe {
            match self.mode() {
                STRIPED => self.striped.realloc(at, layout, size),
                PROCESS => System.realloc(at, layout, size),
                _ => MiMalloc.realloc(at, layout, size),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blocks of every alignment start where their layout says, are zero where asked, and
    /// keep their bytes through resizes up and down.
    #[test]
    fn blocks_keep_their_bytes_and_alignment() {
        let heaps = Striped::new();
        let fill = |at: *mut u8, len: usize| {
            for i in 0..len {
                // SAFETY: inside the block.
                unsafe { at.add(i).write(i as u8) };
            }
        };
        for align in [1usize, 8, 16, 32, 64, 4096] {
            for size in [1usize, 15, 16, 17, 1000, 70_000, 700_000] {
                let layout = |len| Layout::from_size_align(len, align).unwrap();
                // SAFETY: valid layouts; each block is resized from the layout it has and
                // released once.
                unsafe {
                    let mut at = heaps.alloc(layout(size), true);
                    assert!(!at.is_null());
                    assert_eq!(at as usize % align, 0, "align {align} size {size}");
                    assert!(std::slice::from_raw_parts(at, size).iter().all(|&b| b == 0));
                    fill(at, size);
                    let mut len = size;
                    for next in [size * 3 + 5, size / 2 + 1, size] {
                        let moved = heaps.realloc(at, layout(len), next);
                        assert!(!moved.is_null());
                        assert_eq!(moved as usize % align, 0, "align {align} size {len} to {next}");
                        assert!(
                            (0..len.min(next)).all(|i| moved.add(i).read() == i as u8),
                            "align {align} size {len} to {next}"
                        );
                        fill(moved, next);
                        (at, len) = (moved, next);
                    }
                    heaps.dealloc(at);
                }
            }
        }
    }

    /// `LARP_HEAPS` names an allocator by any case and with blanks around it; anything
    /// else leaves the choice to the host.
    #[test]
    fn larp_heaps_names_an_allocator() {
        assert_eq!(named(b"process"), PROCESS);
        assert_eq!(named(b"0"), PROCESS);
        assert_eq!(named(b" Striped "), STRIPED);
        assert_eq!(named(b"1"), STRIPED);
        assert_eq!(named(b"MIMALLOC"), MIMALLOC);
        assert_eq!(named(b""), UNDECIDED);
        assert_eq!(named(b"heap"), UNDECIDED);
    }

    /// A block made by one thread is released by another, into the heap it came from.
    #[test]
    fn a_block_is_released_by_another_thread() {
        let heaps = Striped::new();
        let layout = Layout::from_size_align(4096, 16).unwrap();
        std::thread::scope(|s| {
            let blocks: Vec<usize> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        // SAFETY: a valid layout; released by the other thread below.
                        let at = unsafe { heaps.alloc(layout, false) };
                        // SAFETY: a block of ours.
                        assert_eq!(unsafe { head(at).read() }[0], heaps.heap() as usize);
                        at as usize
                    })
                    .join()
                    .unwrap()
                })
                .collect();
            // (threads that follow one another take different heaps)
            let made = heaps.heaps.iter().filter(|h| !h.load(Relaxed).is_null()).count();
            assert!(made >= 2, "{made} heaps for 8 threads");
            for at in blocks {
                // SAFETY: a block of ours, released once.
                unsafe { heaps.dealloc(at as *mut u8) };
            }
        });
    }
}

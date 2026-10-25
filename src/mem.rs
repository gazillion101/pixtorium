//! W-23: how much memory the editor holds, so the web build can
//! refuse a step it cannot hold instead of crashing. A browser gives the
//! editor at most 4 GB and running out traps the whole page; the desktop
//! has the operating system's memory and is not limited here.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

static USED: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

/// The system allocator, counting the bytes it holds.
pub struct Counting;

// SAFETY: every call is passed straight to the system allocator; only the
// count is added.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let u = USED.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(u, Ordering::Relaxed);
        }
        p
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            let u = USED.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(u, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        USED.fetch_sub(l.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            let u = USED.fetch_add(new, Ordering::Relaxed) + new;
            PEAK.fetch_max(u, Ordering::Relaxed);
            USED.fetch_sub(l.size(), Ordering::Relaxed);
        }
        q
    }
}

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOC: Counting = Counting;

/// W-22: (held, the WebAssembly memory's size) in MB; 0 on the
/// desktop.
pub fn memory_mb() -> (u64, u64) {
    #[cfg(target_arch = "wasm32")]
    let wasm = core::arch::wasm32::memory_size(0) as u64 * 65536;
    #[cfg(not(target_arch = "wasm32"))]
    let wasm = 0;
    (used() as u64 / 1_000_000, wasm / 1_000_000)
}

/// The most held at once, in MB, since the last call (then reset).
pub fn take_peak_mb() -> u64 {
    PEAK.swap(USED.load(Ordering::Relaxed), Ordering::Relaxed) as u64 / 1_000_000
}

/// Bytes the editor holds now (0 on the desktop, where it is not counted).
pub fn used() -> usize {
    USED.load(Ordering::Relaxed)
}

/// What the editor may hold in the browser: 3 GB of the 4 GB a page gets,
/// the rest for the short-lived copies an operation makes.
pub const BUDGET: u64 = 3 << 30;

/// Estimates are in 64 bits: in the browser `usize` is 32 bits and a
/// 100-megapixel estimate would overflow it.
///
/// Bytes a pixel takes once a picture is open (measured: 12 MP held 468 MB,
/// 35 MP 1.9 GB), and for each further layer or edit of it.
pub const OPEN_PER_PIXEL: u64 = 56;
pub const EDIT_PER_PIXEL: u64 = 16;

/// The refusal when `need` more bytes would pass `budget` with `used` held.
pub fn check_with(used: u64, need: u64, budget: u64) -> Result<(), String> {
    if used.saturating_add(need) <= budget {
        return Ok(());
    }
    Err(crate::i18n::en_args(
        "There isn't enough memory left in the browser for this (about {mb} MB more is needed). Close other images or layers you don't need, or use the desktop app for very large pictures.",
        &[("mb", &need.div_ceil(1_000_000))],
    ))
}

/// W-23: may a step that needs about `need` more bytes start? Always on the
/// desktop.
pub fn room_for(need: u64) -> Result<(), String> {
    if cfg!(target_arch = "wasm32") {
        check_with(used() as u64, need, BUDGET)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// W-23: a step that fits starts; one that would pass the budget is
    /// refused with the amount in megabytes; nothing overflows.
    #[test]
    fn the_budget_refuses_what_does_not_fit() {
        assert!(check_with(1 << 30, 1 << 30, BUDGET).is_ok());
        // 100 megapixels at 56 bytes: 5.6 GB, said as such (not capped).
        let e = check_with(0, 100_000_000 * OPEN_PER_PIXEL, BUDGET).unwrap_err();
        assert!(e.contains("about 5600 MB more"), "{e}");
        let e = check_with(2 << 30, 2_000_000_000, BUDGET).unwrap_err();
        assert!(
            e.starts_with("There isn't enough memory left in the browser"),
            "{e}"
        );
        assert!(e.contains("about 2000 MB more"), "{e}");
        assert!(check_with(u64::MAX, u64::MAX, BUDGET).is_err());
        assert!(room_for(u64::MAX / 2).is_ok(), "the desktop is not limited");
    }

    /// W-23: the counting allocator counts what it hands out and gets back.
    #[test]
    fn the_allocator_counts() {
        let a = Counting;
        let l = Layout::from_size_align(1 << 20, 8).unwrap();
        let before = used();
        unsafe {
            let p = a.alloc(l);
            assert!(!p.is_null());
            assert_eq!(used(), before + (1 << 20));
            let q = a.realloc(p, l, 3 << 20);
            assert_eq!(used(), before + (3 << 20));
            a.dealloc(q, Layout::from_size_align(3 << 20, 8).unwrap());
        }
        assert_eq!(used(), before);
    }
}

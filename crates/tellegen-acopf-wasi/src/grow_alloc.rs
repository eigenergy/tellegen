//! The reactor's allocator: the system allocator, growing linear memory in
//! larger steps.
//!
//! dlmalloc extends its free top by just enough 64 KiB pages whenever a
//! request does not fit, and Chromium charges each grow by how much memory is
//! already in use, so building a large model spends most of its time growing
//! memory. After a small request grew memory, this allocator takes one block
//! of an eighth of linear memory (1 MiB to 64 MiB) from the system allocator
//! and returns it at once. dlmalloc grows for that block in one step and
//! keeps it in its free top, so the requests after it are served without
//! growing.
//!
//! `tellegen-wasm`'s `alloc_stats` does the same for the main browser module,
//! together with its heap counters; keep the step sizes in line.

use std::alloc::{GlobalAlloc, Layout, System};

pub(crate) struct GrowAhead;

const PAGE_BYTES: usize = 65_536;
const MIN_STEP_PAGES: usize = 16;
const MAX_STEP_PAGES: usize = 1_024;

/// Pages to grow ahead once linear memory has reached `pages`.
fn step_pages(pages: usize) -> usize {
    (pages / 8).clamp(MIN_STEP_PAGES, MAX_STEP_PAGES)
}

/// The step to grow ahead by after a request took linear memory from `before`
/// to `after` pages. None when memory did not grow, or grew by a step or more:
/// large requests come in doubling runs while a buffer is built, and headroom
/// left after one would sit unused below the next.
fn step_after(before: usize, after: usize) -> Option<usize> {
    let step = step_pages(after);
    (after != before && after - before < step).then_some(step)
}

/// Linear memory size in pages; zero off wasm, where nothing grows ahead.
fn memory_pages() -> usize {
    #[cfg(target_arch = "wasm32")]
    {
        core::arch::wasm32::memory_size::<0>()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0
    }
}

fn grow_ahead(pages_before: usize) {
    let Some(step) = step_after(pages_before, memory_pages()) else {
        return;
    };
    let Ok(layout) = Layout::from_size_align(step * PAGE_BYTES, 16) else {
        return;
    };
    // SAFETY: the block goes straight back to the allocator that returned it,
    // with the same layout, and is never read or written. A null return (no
    // room left to grow) leaves nothing to return.
    unsafe {
        let block = System.alloc(layout);
        if !block.is_null() {
            System.dealloc(block, layout);
        }
    }
}

// SAFETY: every call forwards to the system allocator unchanged; growing ahead
// only takes and returns a block of its own.
unsafe impl GlobalAlloc for GrowAhead {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pages = memory_pages();
        // SAFETY: forwarded from the caller.
        let ptr = unsafe { System.alloc(layout) };
        grow_ahead(pages);
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pages = memory_pages();
        // SAFETY: forwarded from the caller.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        grow_ahead(pages);
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwarded from the caller.
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let pages = memory_pages();
        // SAFETY: forwarded from the caller.
        let moved = unsafe { System.realloc(ptr, layout, new_size) };
        grow_ahead(pages);
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_ahead_by_an_eighth_of_memory_from_one_to_sixty_four_mebibytes() {
        let mib = |pages: usize| (pages * PAGE_BYTES) >> 20;
        assert_eq!(mib(step_pages(0)), 1);
        assert_eq!(mib(step_pages(4_096)), 32);
        // The wasm32 maximum, 4 GiB, still steps by 64 MiB.
        assert_eq!(mib(step_pages(65_536)), 64);
    }

    #[test]
    fn only_a_small_grow_is_followed_by_a_step() {
        assert_eq!(step_after(4_096, 4_096), None);
        assert_eq!(step_after(4_096, 4_097), Some(512));
        assert_eq!(step_after(4_096, 8_192), None);
    }
}

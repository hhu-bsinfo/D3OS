/* ╔═════════════════════════════════════════════════════════════════════════╗
   ║ Module: memory                                                          ║
   ╟─────────────────────────────────────────────────────────────────────────╢
   ║ Memory management, in three layers:                                     ║
   ║   - phys     physical memory                                            ║
   ║   - virt     virtual memory                                             ║
   ║   - kalloc   kernel heap and stacks                                     ║
   ╚═════════════════════════════════════════════════════════════════════════╝
*/
pub mod phys;
pub mod virt;
pub mod kalloc;

// Re-exports: former paths stay valid
pub use phys::{mem_map, nvmem};
#[cfg(feature = "frame_alloc_locking")]
pub use phys::frames;
#[cfg(feature = "frame_alloc_lockfree")]

use x86_64::PhysAddr;
use x86_64::structures::paging::PhysFrame;
use x86_64::structures::paging::Size4KiB;


// Re-exports keeping former import paths valid (will be removed later)
pub use phys::frames_lf;
pub use phys::{
    alloc_frames, dump, frame_allocator_locked, free_frames, get_free_frames, get_total_free_frames, init, init_total_free_frames,
};
pub use virt::{addr_space, pages, shm, vma};
pub use kalloc::{heap, stack};


#[derive(PartialEq)]
#[derive(Clone, Copy, Debug)]
pub enum MemorySpace {
    Kernel,
    User
}

pub const PAGE_SIZE: usize = 0x1000;


/// Helper function to convert a u64 address to a PhysFrame.
/// The given address is aligned up to the page size (4 KiB).
pub(super) fn frame_from_u64(addr: u64) -> Result<PhysFrame<Size4KiB>, x86_64::structures::paging::page::AddressNotAligned> {
    let pa = PhysAddr::new(addr).align_up(PAGE_SIZE as u64);
    PhysFrame::from_start_address(pa)
}

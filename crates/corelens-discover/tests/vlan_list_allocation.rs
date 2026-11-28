//! A list of VLANs as a device prints it is turned into the VLANs it names
//! without growing with the length of the list.
//!
//! `1-4094` is seven characters and four thousand numbers. Each range of a
//! list was added to the result as it was read and the repeats taken out at
//! the end, so a line of a megabyte asked for more than a gigabyte, and one
//! at the session's own limit for more than the machine has: the
//! application went down with it. A test of its own, because it counts what
//! the whole test binary allocates.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = LIVE.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
        PEAK.fetch_max(now, Ordering::SeqCst);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::SeqCst);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn a_long_list_of_vlans_takes_no_more_room_than_the_vlans_there_are() {
    let text = "1-4094,".repeat(20_000);
    let before = LIVE.load(Ordering::SeqCst);
    PEAK.store(before, Ordering::SeqCst);
    let vlans = corelens_discover::vlans::expand_vlan_list(&text);
    let grew = PEAK.load(Ordering::SeqCst).saturating_sub(before);
    assert_eq!(vlans.len(), 4094);
    assert_eq!((vlans[0], vlans[4093]), (1, 4094));
    assert!(grew < 1024 * 1024, "reading the list took {grew} bytes");
}

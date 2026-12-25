//! Memory the process has finished with, handed back to the system.
//!
//! On Linux the C library keeps what is freed: each thread that allocates is
//! given an arena of its own, and an arena's freed memory stays with the
//! process for that arena's next allocation. A collection run, its topology
//! and the timeline's count each build graphs of tens of megabytes and drop
//! them again, on whichever thread is free, so every thread's arena grew to
//! the size of the largest of them and stayed there. Nothing was held; the
//! process was only never smaller again. Windows and macOS hand freed memory
//! back by themselves.

/// Hands back what has been freed. Called at the end of work that allocated
/// a great deal, off the window's thread; it takes some milliseconds.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim` takes no pointer and may be called from any
    // thread at any time: it locks each arena as it goes.
    unsafe {
        libc::malloc_trim(0);
    }
}

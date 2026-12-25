//! What was typed into an open session and the device has not taken yet.
//!
//! A device that stops taking input (its receive window closed, a console
//! held by flow control, a switch busy with the last paste) must not stop
//! the session: it goes on being read, which is often what lets the device
//! take more, and it can be closed. So what is typed is put here and
//! written as the device takes it, and how much is waiting can be asked
//! from anywhere, which is how what may be typed is bounded.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// How many bytes are waiting in an [`Outbox`], read from another thread.
#[derive(Debug, Clone, Default)]
pub struct Waiting(Arc<AtomicUsize>);

impl Waiting {
    pub fn bytes(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }

    pub(crate) fn add(&self, n: usize) {
        self.0.fetch_add(n, Ordering::SeqCst);
    }

    pub(crate) fn taken(&self, n: usize) {
        self.0.fetch_sub(n, Ordering::SeqCst);
    }
}

/// Bytes in the order they were typed, taken from the front.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    bytes: Vec<u8>,
    /// How many of `bytes` have gone.
    gone: usize,
    waiting: Waiting,
}

impl Outbox {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        self.waiting.add(bytes.len());
    }

    /// What is still to be written, in order.
    pub(crate) fn rest(&self) -> &[u8] {
        &self.bytes[self.gone..]
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.gone == self.bytes.len()
    }

    /// The first `n` of [`Outbox::rest`] have gone.
    pub(crate) fn wrote(&mut self, n: usize) {
        let n = n.min(self.bytes.len() - self.gone);
        self.gone += n;
        self.waiting.taken(n);
        // Kept until half of it has gone, so a long paste is not moved down
        // at every write.
        if self.gone * 2 >= self.bytes.len() {
            self.bytes.drain(..self.gone);
            self.gone = 0;
        }
    }

    pub(crate) fn waiting(&self) -> Waiting {
        self.waiting.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_leave_in_the_order_they_came_and_are_counted() {
        let mut out = Outbox::default();
        let waiting = out.waiting();
        out.push(b"show ");
        out.push(b"version\r");
        assert_eq!(waiting.bytes(), 13);
        let mut sent = Vec::new();
        for n in [1, 3, 2, 6, 1] {
            sent.extend_from_slice(&out.rest()[..n]);
            out.wrote(n);
            if n == 3 {
                out.push(b"\n");
            }
        }
        assert_eq!(sent, b"show version\r");
        assert_eq!((out.rest(), waiting.bytes()), (&b"\n"[..], 1));
        out.wrote(1);
        assert!(out.is_empty());
        assert_eq!(waiting.bytes(), 0);
    }
}

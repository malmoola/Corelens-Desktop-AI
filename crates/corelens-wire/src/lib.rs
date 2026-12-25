//! What the app's own HTTPS clients share, written once.
//!
//! [`tls`] is the part of a certificate check that is the same whatever a
//! client decides about the certificate itself: the handshake's signatures
//! are checked against aws-lc-rs's algorithms, and a leaf is named by the
//! SHA-256 of its DER. [`http1`] reads one HTTP/1.1 answer, read to the end
//! of its connection, into status, headers and body.
//!
//! Neither opens a connection or sends anything.

pub mod http1;
pub mod tls;

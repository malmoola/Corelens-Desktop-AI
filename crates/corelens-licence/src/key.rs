//! The publisher's public key: the one place the application holds it.
//!
//! Only the public half is here. The private half signs licences on the
//! publisher's own machine and is never part of the source, the build or the
//! application; `tests/no_private_key.rs` searches the tree for it.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use ed25519_dalek::VerifyingKey;

/// The Ed25519 public key licences are checked against, as base64 of its
/// 32 bytes. Replacing it refuses every licence signed with the old key.
pub const PUBLISHER_KEY: &str = "dc3c3h4BR5fmMJs6rBLt5LTeODqR0qEFQ/UglMA7uiE=";

/// [`PUBLISHER_KEY`] as a key. Its validity is held by a test, so this
/// cannot fail in a build that passed them.
pub fn publisher_key() -> VerifyingKey {
    parse_public_key(PUBLISHER_KEY).expect("the publisher key is a valid Ed25519 public key")
}

/// Reads an Ed25519 public key written as base64 of its 32 bytes, refusing
/// a point that is not on the curve or one of small order, which would accept
/// forged signatures.
pub fn parse_public_key(text: &str) -> Result<VerifyingKey, String> {
    let bytes = B64
        .decode(text.trim())
        .map_err(|e| format!("the public key is not base64 ({e})"))?;
    let bytes: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| format!("the public key is {} bytes, not 32", bytes.len()))?;
    let key = VerifyingKey::from_bytes(&bytes)
        .map_err(|_| "the public key is not a point on Ed25519".to_string())?;
    if key.is_weak() {
        return Err("the public key is of small order".into());
    }
    Ok(key)
}

/// A public key written the way [`parse_public_key`] reads it.
pub fn public_key_text(key: &VerifyingKey) -> String {
    B64.encode(key.as_bytes())
}

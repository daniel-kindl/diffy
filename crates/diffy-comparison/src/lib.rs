//! Comparison contracts: immutable snapshots.
//!
//! A [`Snapshot`] holds the raw bytes of one input at one moment. It has no
//! method that changes the bytes.

pub mod canonical;
pub mod image;
pub mod profile;
pub mod text;

use sha2::{Digest, Sha256};
use std::sync::Arc;

/// The empty side of a new or a deleted file, by the name that Git gives it. It is
/// the source of that side on each platform, also where the system has another name
/// for the device, so nothing opens it: its content is empty.
pub const NULL_DEVICE: &str = "/dev/null";

/// Where a snapshot came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    File(String),
    Text(String),
    GitObject(String),
}

/// The content identity: the SHA-256 of the raw bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ContentId([u8; 32]);

impl ContentId {
    /// Read an identity back from its hex form. `None` when it is not 64 hex digits.
    pub fn from_hex(hex: &str) -> Option<Self> {
        if hex.len() != 64 || !hex.is_ascii() {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(Self(out))
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// A fixed copy of one input. Cloning is cheap and shares the same bytes.
#[derive(Clone, Debug)]
pub struct Snapshot {
    source: Source,
    raw: Arc<[u8]>,
    id: ContentId,
}

impl Snapshot {
    pub fn new(source: Source, raw: impl Into<Vec<u8>>) -> Self {
        let raw: Arc<[u8]> = raw.into().into();
        let id = ContentId(Sha256::digest(&raw).into());
        Self { source, raw, id }
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    /// The original bytes, exactly as read.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub fn id(&self) -> ContentId {
        self.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_round_trips_through_hex() {
        let id = Snapshot::new(Source::Text("t".into()), b"x".to_vec()).id();
        assert_eq!(ContentId::from_hex(&id.to_hex()), Some(id));
        assert_eq!(ContentId::from_hex("zz"), None);
        assert_eq!(ContentId::from_hex(&"g".repeat(64)), None);
    }

    #[test]
    fn same_bytes_give_the_same_identity() {
        let a = Snapshot::new(Source::Text("a".into()), b"x".to_vec());
        let b = Snapshot::new(Source::File("b".into()), b"x".to_vec());
        assert_eq!(a.id(), b.id());
        assert_eq!(a.id().to_hex().len(), 64);
    }
}

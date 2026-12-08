//! Finite wire vocabulary trait [`ClosedSet`] and bounded diagnostic error
//! [`ClosedSetError`].

use alloc::string::String;
use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};
use core::marker::PhantomData;

use crate::kernel::Value;

/// Maximum Unicode scalar characters retained in [`ClosedSetError::received`].
pub const CLOSED_SET_ERROR_MAX_CHARS: usize = 64;

/// Bounded error returned when parsing an unrecognized [`ClosedSet`] wire string.
///
/// Retains at most [`CLOSED_SET_ERROR_MAX_CHARS`] characters of the rejected
/// input so untrusted payloads cannot inflate error memory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClosedSetError<K> {
    received: String,
    _key: PhantomData<fn() -> K>,
}

impl<K> ClosedSetError<K> {
    /// Create a bounded error retaining at most 64 chars of `raw`.
    #[must_use]
    pub fn new(raw: &str) -> Self {
        let mut received = String::new();
        for ch in raw.chars().take(CLOSED_SET_ERROR_MAX_CHARS) {
            received.push(ch);
        }
        Self { received, _key: PhantomData }
    }

    /// Borrow the bounded snippet of the rejected wire string.
    #[inline]
    #[must_use]
    pub fn received(&self) -> &str {
        self.received.as_str()
    }
}

impl<K> Display for ClosedSetError<K> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "unrecognized closed-set wire value {:?}", self.received)
    }
}

impl<K: Debug> Error for ClosedSetError<K> {}

/// Finite, bijective set of unit enum variants backed by canonical wire strings.
pub trait ClosedSet: Sized + Copy + Eq + Debug + Value + 'static {
    /// Total number of variants in the closed set (`>= 1`).
    const COUNT: usize;

    /// Zero-based declaration index in `0..Self::COUNT`.
    fn index(self) -> usize;

    /// Canonical wire string for `self`.
    fn as_str(self) -> &'static str;

    /// All variants in declaration order (`len() == Self::COUNT`).
    fn members() -> &'static [Self];

    /// Parse a canonical wire string into a member of `Self`.
    ///
    /// # Errors
    ///
    /// Returns [`ClosedSetError`] when `raw` does not match any variant's wire string.
    fn parse(raw: &str) -> Result<Self, ClosedSetError<Self>> {
        for &member in Self::members() {
            if member.as_str() == raw {
                return Ok(member);
            }
        }
        Err(ClosedSetError::new(raw))
    }
}

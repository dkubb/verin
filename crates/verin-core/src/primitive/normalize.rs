//! Built-in ingress string normalizers (`Trim`, `ToAsciiUppercase`,
//! `ToAsciiLowercase`).
//!
//! Normalizers implement [`Normalize`] and intentionally do **not** implement
//! [`crate::Predicate`], keeping ingress canonicalization strictly separated
//! from pure carried invariants.

use alloc::string::String;

use crate::kernel::Normalize;

/// Strip leading and trailing Unicode whitespace (`str::trim`).
pub struct Trim;

impl Normalize<String> for Trim {
    #[inline]
    fn normalize(raw: String) -> String {
        let trimmed = raw.trim();
        if trimmed.len() == raw.len() { raw } else { String::from(trimmed) }
    }
}

/// Convert ASCII letters to uppercase (`str::make_ascii_uppercase`).
pub struct ToAsciiUppercase;

impl Normalize<String> for ToAsciiUppercase {
    #[inline]
    fn normalize(mut raw: String) -> String {
        raw.make_ascii_uppercase();
        raw
    }
}

/// Convert ASCII letters to lowercase (`str::make_ascii_lowercase`).
pub struct ToAsciiLowercase;

impl Normalize<String> for ToAsciiLowercase {
    #[inline]
    fn normalize(mut raw: String) -> String {
        raw.make_ascii_lowercase();
        raw
    }
}

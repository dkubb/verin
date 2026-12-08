//! Quarantined Unicode NFC normalizer and predicate adapter.

use alloc::string::String;
use core::error::Error;
use core::fmt::{self, Display, Formatter};

use unicode_normalization::UnicodeNormalization;

use crate::kernel::{Normalize, Predicate};

/// Error returned when a string is not in Unicode Normalization Form C (NFC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotNfcError;

impl Display for NotNfcError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("string must be in Unicode NFC form")
    }
}

impl Error for NotNfcError {}

/// Ingress normalizer converting a [`String`] to Unicode NFC form.
pub struct NormalizeNfc;

impl Normalize<String> for NormalizeNfc {
    #[inline]
    fn normalize(raw: String) -> String {
        if unicode_normalization::is_nfc(&raw) { raw } else { raw.nfc().collect() }
    }
}

/// Pure predicate requiring a `&str` to already be in Unicode NFC form.
pub struct IsNfc;

impl Predicate<str> for IsNfc {
    type Error = NotNfcError;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if unicode_normalization::is_nfc(value) { Ok(()) } else { Err(NotNfcError) }
    }
}

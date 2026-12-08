//! Quarantined `regex` predicate adapter (`MatchesRegex`).

use core::error::Error;
use core::fmt::{self, Display, Formatter};
use core::marker::PhantomData;

use regex::Regex;

use crate::kernel::Predicate;

/// User-supplied compiled regular expression provider for [`MatchesRegex`].
pub trait RegexPattern {
    /// Return a reference to the compiled [`Regex`].
    fn regex() -> &'static Regex;
}

/// Error returned when a string does not match the required regular expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PatternMismatch;

impl Display for PatternMismatch {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("string does not match required pattern")
    }
}

impl Error for PatternMismatch {}

/// Predicate requiring a `&str` to match `P::regex()`.
pub struct MatchesRegex<P>(PhantomData<fn() -> P>);

impl<P: RegexPattern> Predicate<str> for MatchesRegex<P> {
    type Error = PatternMismatch;

    #[inline]
    fn check(value: &str) -> Result<(), Self::Error> {
        if P::regex().is_match(value) { Ok(()) } else { Err(PatternMismatch) }
    }
}

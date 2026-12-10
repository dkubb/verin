//! Compile-time human-readable `Duration` bounds (`RetryBackoff`).
//!
//! Least-power choice: declare the exact operational retry window directly
//! in natural duration units (`250ms..=30s`) instead of storing raw `u64`
//! milliseconds or scattering `clamp` calls across retry loops.

use core::time::Duration;

/// Initial exponential-backoff delay between 250 milliseconds and 30 seconds.
///
/// Inverted bounds (`30s..=250ms`), overflowing literals, or missing units
/// fail at compile time.
#[verin::domain(250ms..=30s)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RetryBackoff(Duration);

/// Upper-bounded request timeout (`<= 5 minutes`).
#[verin::domain(..=5m)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestTimeout(Duration);

impl RetryBackoff {
    /// Checked at compile time: changing `1` to `0` (or `const_from_millis::<10>()`) fails to compile.
    pub const DEFAULT: Self = Self::const_from_secs::<1>();

    /// Maximum allowed backoff delay checked at compile time.
    pub const MAX: Self = Self::const_from_secs::<30>();
}

/// Compute the next backoff step capped at 30 seconds.
fn next_backoff(current: RetryBackoff) -> RetryBackoff {
    let doubled = current.as_inner().saturating_mul(2);
    RetryBackoff::try_new(doubled).unwrap_or(RetryBackoff::MAX)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let first = RetryBackoff::DEFAULT;
    assert_eq!(first.as_inner().as_secs(), 1);

    let second = next_backoff(first);
    assert_eq!(second.as_inner().as_secs(), 2);

    let too_short = Duration::from_millis(50);
    assert_eq!(
        RetryBackoff::try_new(too_short),
        Err(RetryBackoffError::BelowMin { value: too_short })
    );

    let timeout = RequestTimeout::try_new(Duration::from_secs(120))?;
    assert_eq!(timeout.as_inner().as_secs(), 120);
    Ok(())
}

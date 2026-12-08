//! Bounded multi-error validation reports for `#[verin::model]` `try_new_all`.

use alloc::vec::Vec;
use core::error::Error;
use core::fmt::{self, Display, Formatter};

/// Default upper bound on errors collected by `try_new_all`.
pub const DEFAULT_MAX_REPORT_ERRORS: usize = 64;

/// Bounded, non-empty list of validation errors returned by `try_new_all`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationReport<E> {
    errors: Vec<E>,
    truncated: bool,
}

impl<E> ValidationReport<E> {
    /// Borrow the collected validation errors (always at least one, at most
    /// the configured cap).
    #[inline]
    #[must_use]
    pub fn errors(&self) -> &[E] {
        &self.errors
    }

    /// Returns `true` if additional errors were omitted because the cap was
    /// reached.
    #[inline]
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Consume the report and return the underlying error vector.
    #[inline]
    #[must_use]
    pub fn into_errors(self) -> Vec<E> {
        self.errors
    }
}

impl<E: Display> Display for ValidationReport<E> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "validation failed with {} error(s): ", self.errors.len())?;
        for (idx, err) in self.errors.iter().enumerate() {
            if idx > 0 {
                f.write_str("; ")?;
            }
            Display::fmt(err, f)?;
        }
        if self.truncated {
            f.write_str(" (truncated)")?;
        }
        Ok(())
    }
}

impl<E: Error + 'static> Error for ValidationReport<E> {}

/// Bounded collector used by `#[verin::model]` `try_new_all` implementations.
#[derive(Debug)]
pub struct ValidationCollector<E> {
    errors: Vec<E>,
    limit: usize,
    truncated: bool,
}

impl<E> ValidationCollector<E> {
    /// Create a collector storing at most `limit.max(1)` errors.
    #[inline]
    #[must_use]
    pub fn with_limit(limit: usize) -> Self {
        Self { errors: Vec::new(), limit: limit.max(1), truncated: false }
    }

    /// Record an error, marking the report truncated once `limit` is reached.
    #[inline]
    pub fn push(&mut self, err: E) {
        if self.errors.len() < self.limit {
            self.errors.push(err);
        } else {
            self.truncated = true;
        }
    }

    /// Returns `true` if no errors have been collected yet.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// Convert collected errors into a [`ValidationReport`] when non-empty.
    #[inline]
    #[must_use]
    pub fn into_report(self) -> Option<ValidationReport<E>> {
        if self.errors.is_empty() {
            None
        } else {
            Some(ValidationReport { errors: self.errors, truncated: self.truncated })
        }
    }
}

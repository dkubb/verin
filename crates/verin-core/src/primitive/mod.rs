//! Built-in verified Layer 1 primitives with atomic per-rule error types.

pub mod index;
pub mod numeric;

pub use index::{IndexBelow, IndexGate, IndexOutOfRange};
pub use numeric::{
    AboveMax, AtLeast, AtLeastGate, AtMost, AtMostGate, BelowMin, Numeric, ParseError, RangeError,
    Within, WithinGate,
};

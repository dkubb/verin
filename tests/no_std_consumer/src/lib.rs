//! Standalone `#![no_std]` + `alloc` downstream consumer proving zero `std::`
//! leakage across `verin-core` and all `verin` procedural macro expansions.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use verin::{TotalMap, Value};

/// Bounded percentage domain in `#![no_std]`.
#[verin::domain(0..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Percent(u8);

/// Bounded index domain in `#![no_std]`.
#[verin::domain(index_below(4))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot(usize);

/// Bounded duration domain with compile-time-only constructors in `#![no_std]`.
#[verin::domain(100ms..=5s)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Backoff(Duration);

/// Normalized and character-checked string domain with borrowed view in `#![no_std]`.
#[verin::domain(normalize(trim, ascii_uppercase), bytes(2..=4), each_char(ascii_alphanumeric), borrowed = CodeRef)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Code(String);

/// Canonical dot-free relative path domain in `#![no_std]`.
#[verin::domain(normal_relative_path)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelPath(String);

/// Finite floating-point domain in `#![no_std]`.
#[verin::domain(finite)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ratio(f64);

/// Bounded floating-point range domain in `#![no_std]`.
#[verin::domain(0.0..=1.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitInterval(f64);

/// Bounded distinct `Vec` domain in `#![no_std]`.
#[verin::domain(len(1..=4), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallIds(Vec<u16>);

/// Bounded `BTreeMap` domain in `#![no_std]`.
#[verin::domain(len_entries(1..=4))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallHeaders(BTreeMap<String, String>);

/// Closed set of modes in `#![no_std]`.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// Fast mode.
    #[verin(wire = "fast")]
    Fast,
    /// Safe mode.
    #[verin(wire = "safe")]
    Safe,
}

/// Multi-field product model with cross-field check in `#![no_std]`.
#[verin::model]
#[verin::check(Inverted, "lo must be <= hi", Self::ordered)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    #[verin(0..=100)]
    lo: u64,
    #[verin(0..=100)]
    hi: u64,
}

impl Window {
    const fn ordered(&self) -> bool {
        self.lo <= self.hi
    }
}

/// Derived immutable value carrier in `#![no_std]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Value)]
pub struct Config {
    /// Percentage cap.
    pub pct: Percent,
    /// Slot index.
    pub slot: Slot,
}

verin::verus! {
    /// Verified pure helper usable in `#![no_std]` with zero `vstd` dependency.
    #[must_use]
    pub const fn clamp_add(a: Percent, b: u8) -> u16
        ensures
            result <= 355,
    {
        (*a.as_inner() as u16) + (b as u16)
    }
}

/// Exercise every domain type, model, closed set, and `TotalMap` in `#![no_std]`.
///
/// # Panics
///
/// Panics only if a known-valid compile-time fixture unexpectedly fails.
#[must_use]
pub fn smoke_no_std() -> bool {
    let pct = Percent::const_new::<25>();
    let slot = Slot::const_new::<2>();
    let backoff = Backoff::const_from_millis::<250>();
    let code = Code::try_new(String::from(" ab1 "));
    let rel = RelPath::try_new(String::from("src/lib.rs"));
    let ratio = Ratio::try_new(0.5);
    let unit = UnitInterval::try_new(0.25);
    let ids = SmallIds::try_new(alloc::vec![1, 2]);
    let mut map = BTreeMap::new();
    let _ = map.insert(String::from("k"), String::from("v"));
    let headers = SmallHeaders::try_new(map);
    let win = Window::try_new(10, 20);
    let total = TotalMap::try_new([(Mode::Fast, 1_u8), (Mode::Safe, 2_u8)]);
    let cfg = Config { pct, slot };

    clamp_add(cfg.pct, 5) == 30
        && *backoff.as_inner() == Duration::from_millis(250)
        && code.is_ok()
        && rel.is_ok()
        && ratio.is_ok()
        && unit.is_ok()
        && ids.is_ok()
        && headers.is_ok()
        && win.is_ok()
        && total.is_ok()
}

#[cfg(test)]
mod tests {
    use super::smoke_no_std;

    #[test]
    fn exercises_all_no_std_domains() {
        assert!(smoke_no_std());
    }
}

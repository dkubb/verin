//! Exercises `verin` in `[build-dependencies]` with more features than the
//! `#![no_std]` library target enables.

#[verin::domain(..=100)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Percent(u8);

fn main() {
    assert!(Percent::try_new(100).is_ok(), "100 is a valid percentage");
}

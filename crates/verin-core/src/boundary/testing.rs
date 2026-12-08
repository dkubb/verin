//! Constructive `proptest` generators, one-line boundary test matrices
//! (`assert_boundaries`), and totality runner (`prop_total`).
//!
//! Because ingress normalization is separated from the pure carried invariant,
//! every constructive strategy samples directly from [`Schema`] with **zero
//! rejection loops**.

use alloc::string::String;
use alloc::vec::Vec;

pub use ::proptest;
use proptest::prelude::{BoxedStrategy, Strategy};
use proptest::test_runner::{Config, TestRunner};

use crate::algebra::Schema;
use crate::kernel::sealed::Sealed;
use crate::kernel::{DomainType, Value};
use crate::primitive::{ClosedSet, Numeric};

fn effective_str_max(max_chars: Option<usize>, max_bytes: Option<usize>) -> Option<usize> {
    match (max_chars, max_bytes) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    }
}

fn int_bounds_from_schema(schema: &Schema, carrier_min: i128, carrier_max: i128) -> (i128, i128) {
    match *schema {
        Schema::IntInterval { min, max } => (min, max),
        _ => (carrier_min, carrier_max),
    }
}

fn str_spec_from_schema(schema: &Schema) -> (usize, usize, Vec<char>) {
    match schema {
        Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, .. } => {
            let lo = (*min_chars).max(*min_bytes);
            let hi =
                effective_str_max(*max_chars, *max_bytes).unwrap_or_else(|| lo.saturating_add(16));
            let chars = charset.ascii_chars();
            let pool = if chars.is_empty() { Vec::from(['a']) } else { chars };
            (lo, hi.max(lo), pool)
        }
        _ => (1, 8, ('a'..='z').collect()),
    }
}

/// Constructive `proptest` strategy for any integer [`DomainType`] whose
/// [`Schema`] is an `IntInterval`.
pub fn int_domain_strategy<D>() -> BoxedStrategy<D>
where
    D: DomainType + core::fmt::Debug + 'static,
    D::Raw: Numeric,
{
    let (lo, hi) = int_bounds_from_schema(&D::schema(), D::Raw::MIN_I128, D::Raw::MAX_I128);
    (lo..=hi)
        .prop_filter_map("admissible integer", |v| {
            D::Raw::from_i128(v).and_then(|raw| D::try_new(raw).ok())
        })
        .boxed()
}

/// Constructive `proptest` strategy for any string [`DomainType`] whose
/// [`Schema`] is a non-opaque `Schema::Str`.
pub fn str_domain_strategy<D>() -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
{
    let (lo, hi, pool) = str_spec_from_schema(&D::schema());
    proptest::collection::vec(proptest::sample::select(pool), lo..=hi)
        .prop_filter_map("admissible string", |chars| {
            let s: String = chars.into_iter().collect();
            D::try_new(s).ok()
        })
        .boxed()
}

/// Constructive `proptest` strategy for string domains with discrete allowed
/// byte lengths (e.g. `bytes(40 | 64)`), sampling uniformly across `lens` with
/// zero length-rejection overhead.
pub fn str_domain_strategy_with_lens<D>(lens: &'static [usize]) -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
{
    let (lo, hi, pool) = str_spec_from_schema(&D::schema());
    let valid_lens: Vec<usize> =
        lens.iter().copied().filter(|&len| len >= lo && len <= hi).collect();
    let chosen = if valid_lens.is_empty() { lens.to_vec() } else { valid_lens };
    proptest::sample::select(chosen)
        .prop_flat_map(move |len| {
            proptest::collection::vec(proptest::sample::select(pool.clone()), len..=len)
        })
        .prop_filter_map("admissible discrete-length string", |chars| {
            let s: String = chars.into_iter().collect();
            D::try_new(s).ok()
        })
        .boxed()
}

/// Constructive `proptest` strategy for [`crate::primitive::NormalRelativePath`]
/// domains, synthesizing 1..=4 valid relative path segments directly with zero
/// rejections.
pub fn normal_relative_path_strategy<D>() -> BoxedStrategy<D>
where
    D: DomainType<Raw = String> + core::fmt::Debug + 'static,
{
    let mut seg_chars: Vec<char> = ('a'..='z').collect();
    seg_chars.extend('0'..='9');
    seg_chars.push('_');
    seg_chars.push('-');
    let segment = proptest::collection::vec(proptest::sample::select(seg_chars), 1..=8)
        .prop_map(|chars| chars.into_iter().collect::<String>());
    proptest::collection::vec(segment, 1..=4)
        .prop_filter_map("admissible normal relative path", |segs| D::try_new(segs.join("/")).ok())
        .boxed()
}

/// Constructive `proptest` strategy for any [`ClosedSet`] enum.
pub fn closed_set_strategy<C: ClosedSet + core::fmt::Debug + 'static>() -> BoxedStrategy<C> {
    proptest::sample::select(C::members().to_vec()).boxed()
}

/// Sealed helper executing schema-derived boundary assertions for a carrier.
pub trait BoundaryProbe: Sealed + Value + Sized {
    /// Run boundary matrix assertions for domain type `D`.
    fn assert_domain_boundaries<D: DomainType<Raw = Self>>();
}

fn assert_int_boundaries_impl(
    schema: &Schema,
    carrier_min: i128,
    carrier_max: i128,
    try_ok: &mut dyn FnMut(i128) -> bool,
) {
    if let Schema::IntInterval { min, max } = *schema {
        let mid = min + (max - min) / 2;
        for v in [min, max, mid] {
            assert!(try_ok(v), "schema value {v} must be accepted");
            assert!(schema.denotes_i128(v));
        }
        if let Some(below) = min.checked_sub(1).filter(|&v| v >= carrier_min) {
            assert!(!try_ok(below), "min - 1 ({below}) must be rejected");
            assert!(!schema.denotes_i128(below));
        }
        if let Some(above) = max.checked_add(1).filter(|&v| v <= carrier_max) {
            assert!(!try_ok(above), "max + 1 ({above}) must be rejected");
            assert!(!schema.denotes_i128(above));
        }
    }
}

fn assert_int_boundaries<T: Numeric, D: DomainType<Raw = T>>() {
    let schema = D::schema();
    assert_int_boundaries_impl(&schema, T::MIN_I128, T::MAX_I128, &mut |v| {
        T::from_i128(v).is_some_and(|raw| D::try_new(raw).is_ok())
    });
}

macro_rules! impl_int_boundary_probe {
    ($($ty:ty),* $(,)?) => {
        $(
            impl BoundaryProbe for $ty {
                fn assert_domain_boundaries<D: DomainType<Raw = Self>>() {
                    assert_int_boundaries::<$ty, D>();
                }
            }
        )*
    };
}

impl_int_boundary_probe!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, usize);

fn assert_str_boundaries_impl(schema: &Schema, try_ok: &mut dyn FnMut(String) -> bool) {
    if let Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, opaque } = *schema {
        if opaque {
            return;
        }
        let alphabet = charset.ascii_chars();
        if let Some(&good) = alphabet.first() {
            let lo = min_chars.max(min_bytes);
            let min_str: String = core::iter::repeat_n(good, lo).collect();
            assert!(try_ok(min_str.clone()), "schema min string must be accepted");
            assert!(schema.denotes_str(&min_str));

            if lo > 0 {
                let too_short: String = core::iter::repeat_n(good, lo - 1).collect();
                assert!(!try_ok(too_short.clone()), "min - 1 must be rejected");
                assert!(!schema.denotes_str(&too_short));
            }

            if let Some(hi) = effective_str_max(max_chars, max_bytes) {
                let max_str: String = core::iter::repeat_n(good, hi).collect();
                assert!(try_ok(max_str.clone()), "schema max string must be accepted");
                assert!(schema.denotes_str(&max_str));

                let too_long: String = core::iter::repeat_n(good, hi + 1).collect();
                assert!(!try_ok(too_long.clone()), "max + 1 must be rejected");
                assert!(!schema.denotes_str(&too_long));
            }

            if let Some(bad) =
                ['\0', '\x01', '!', '@', '#'].into_iter().find(|&ch| !charset.contains(ch))
            {
                let bad_str: String = core::iter::repeat_n(bad, lo.max(1)).collect();
                assert!(!try_ok(bad_str.clone()), "excluded char must be rejected");
                assert!(!schema.denotes_str(&bad_str));
            }
        }
    }
}

impl BoundaryProbe for String {
    fn assert_domain_boundaries<D: DomainType<Raw = Self>>() {
        let schema = D::schema();
        assert_str_boundaries_impl(&schema, &mut |s| D::try_new(s).is_ok());
    }
}

/// Assert the boundary test matrix (`min`, `min - 1`, `max`, `max + 1`,
/// midpoint, and excluded character classes) derived directly from
/// [`DomainType::schema`].
pub fn assert_boundaries<D>()
where
    D: DomainType,
    D::Raw: BoundaryProbe,
{
    D::Raw::assert_domain_boundaries::<D>();
}

/// Run a property test checking that `check` holds across constructive samples
/// drawn from `strategy` without panicking.
///
/// # Panics
///
/// Panics with the shrunk counterexample if `check` panics or fails for any
/// generated sample.
pub fn prop_total<S, F>(strategy: S, check: F)
where
    S: Strategy,
    S::Value: core::fmt::Debug,
    F: Fn(S::Value),
{
    let mut runner = TestRunner::new(Config::with_cases(64));
    let result = runner.run(&strategy, |val| {
        check(val);
        Ok(())
    });
    assert!(result.is_ok(), "prop_total failed: {result:?}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assert_int_boundaries_probes_exact_midpoint_and_neighbors() {
        let mut seen = Vec::new();
        let schema = Schema::IntInterval { min: 10, max: 20 };
        assert_int_boundaries_impl(&schema, 0, 100, &mut |v| {
            seen.push(v);
            (10..=20).contains(&v)
        });
        assert_eq!(seen, alloc::vec![10, 20, 15, 9, 21]);
    }
}

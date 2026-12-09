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
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod test_support {
    use alloc::string::String;
    use core::marker::PhantomData;

    use crate::algebra::{CharSet, PredicateSchema, Schema};
    use crate::composition::And;
    use crate::kernel::{DomainType, Predicate, Refined, Value};
    use crate::primitive::{
        AsciiLowercase, AsciiUppercase, AtLeast, AtMost, ClosedSet, EachChar, LenBytes, LenChars,
        NonEmpty, NormalRelativePath, StrRule, Within,
    };

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PredSchema;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct OpaqueSchema;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct EmptyCharsetSchema;

    pub struct TestDom<Raw: Value, Pred, S>(Refined<Raw, Pred>, PhantomData<S>);

    impl<Raw: Value + core::fmt::Debug, Pred, S> core::fmt::Debug for TestDom<Raw, Pred, S> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            self.0.fmt(f)
        }
    }

    impl<Raw: Value, Pred, S> Value for TestDom<Raw, Pred, S> {}

    impl<Raw, Pred> DomainType for TestDom<Raw, Pred, PredSchema>
    where
        Raw: Value,
        Pred: Predicate<Raw> + PredicateSchema<Raw>,
    {
        type Raw = Raw;
        type Predicate = Pred;
        type Error = Pred::Error;

        fn try_new(raw: Raw) -> Result<Self, Self::Error> {
            Refined::try_new(raw).map(|r| Self(r, PhantomData))
        }
        fn as_inner(&self) -> &Raw {
            self.0.as_inner()
        }
        fn into_inner(self) -> Raw {
            self.0.into_inner()
        }
        fn as_refined(&self) -> &Refined<Raw, Pred> {
            &self.0
        }
        fn into_refined(self) -> Refined<Raw, Pred> {
            self.0
        }
        fn from_refined(refined: Refined<Raw, Pred>) -> Self {
            Self(refined, PhantomData)
        }
        fn schema() -> Schema {
            Pred::schema()
        }
    }

    impl<Raw, Pred> DomainType for TestDom<Raw, Pred, OpaqueSchema>
    where
        Raw: Value,
        Pred: Predicate<Raw>,
    {
        type Raw = Raw;
        type Predicate = Pred;
        type Error = Pred::Error;

        fn try_new(raw: Raw) -> Result<Self, Self::Error> {
            Refined::try_new(raw).map(|r| Self(r, PhantomData))
        }
        fn as_inner(&self) -> &Raw {
            self.0.as_inner()
        }
        fn into_inner(self) -> Raw {
            self.0.into_inner()
        }
        fn as_refined(&self) -> &Refined<Raw, Pred> {
            &self.0
        }
        fn into_refined(self) -> Refined<Raw, Pred> {
            self.0
        }
        fn from_refined(refined: Refined<Raw, Pred>) -> Self {
            Self(refined, PhantomData)
        }
        fn schema() -> Schema {
            Schema::Opaque
        }
    }

    impl DomainType for TestDom<String, StrRule<LenChars<0, 0>>, EmptyCharsetSchema> {
        type Raw = String;
        type Predicate = StrRule<LenChars<0, 0>>;
        type Error = <StrRule<LenChars<0, 0>> as Predicate<String>>::Error;

        fn try_new(raw: String) -> Result<Self, Self::Error> {
            Refined::try_new(raw).map(|r| Self(r, PhantomData))
        }
        fn as_inner(&self) -> &String {
            self.0.as_inner()
        }
        fn into_inner(self) -> String {
            self.0.into_inner()
        }
        fn as_refined(&self) -> &Refined<String, Self::Predicate> {
            &self.0
        }
        fn into_refined(self) -> Refined<String, Self::Predicate> {
            self.0
        }
        fn from_refined(refined: Refined<String, Self::Predicate>) -> Self {
            Self(refined, PhantomData)
        }
        fn schema() -> Schema {
            Schema::Str {
                min_chars: 0,
                max_chars: Some(0),
                min_bytes: 0,
                max_bytes: Some(0),
                charset: CharSet::EMPTY,
                opaque: false,
            }
        }
    }

    pub type DomI8 = TestDom<i8, Within<1, 10>, PredSchema>;
    pub type DomI16 = TestDom<i16, Within<1, 10>, PredSchema>;
    pub type DomI32 = TestDom<i32, Within<1, 10>, PredSchema>;
    pub type DomI64 = TestDom<i64, Within<1, 10>, PredSchema>;
    pub type DomI128 = TestDom<i128, Within<1, 10>, PredSchema>;
    pub type DomIsize = TestDom<isize, Within<1, 10>, PredSchema>;
    pub type DomU8 = TestDom<u8, Within<1, 10>, PredSchema>;
    pub type DomU16 = TestDom<u16, Within<1, 10>, PredSchema>;
    pub type DomU32 = TestDom<u32, Within<1, 10>, PredSchema>;
    pub type DomU64 = TestDom<u64, Within<1, 10>, PredSchema>;
    pub type DomUsize = TestDom<usize, Within<1, 10>, PredSchema>;
    pub type ZeroFloorU8 = TestDom<u8, AtMost<100>, PredSchema>;
    pub type MaxCeilU8 = TestDom<u8, AtLeast<10>, PredSchema>;
    pub type OpaqueIntU8 = TestDom<u8, Within<1, 5>, OpaqueSchema>;

    pub type AsciiBoundedStr =
        TestDom<String, StrRule<And<LenChars<2, 4>, EachChar<AsciiUppercase>>>, PredSchema>;
    pub type ByteBoundedStr = TestDom<String, StrRule<LenBytes<1, 6>>, PredSchema>;
    pub type BothBoundedOptStr = TestDom<
        String,
        StrRule<And<LenBytes<0, 4>, And<LenChars<0, 5>, EachChar<AsciiLowercase>>>>,
        PredSchema,
    >;
    pub type UnboundedNonEmptyStr = TestDom<String, StrRule<NonEmpty>, PredSchema>;
    pub type EmptyCharsetStr = TestDom<String, StrRule<LenChars<0, 0>>, EmptyCharsetSchema>;
    pub type RelPathStr = TestDom<String, StrRule<NormalRelativePath>, PredSchema>;
    pub type OpaqueSchemaStr = TestDom<String, StrRule<NonEmpty>, OpaqueSchema>;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TestTier {
        Free,
        Pro,
    }
    impl Value for TestTier {}
    impl ClosedSet for TestTier {
        const COUNT: usize = 2;

        fn index(self) -> usize {
            match self {
                Self::Free => 0,
                Self::Pro => 1,
            }
        }

        fn as_str(self) -> &'static str {
            match self {
                Self::Free => "free",
                Self::Pro => "pro",
            }
        }

        fn members() -> &'static [Self] {
            &[Self::Free, Self::Pro]
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod int_domain_strategy {
        use proptest::test_runner::{Config, TestRunner};

        use super::super::int_domain_strategy;
        use super::super::test_support::{DomU8, OpaqueIntU8};
        use crate::kernel::DomainType;

        #[test]
        fn generates_admissible_values_for_interval_and_opaque_domains() {
            type HighBand = super::super::test_support::TestDom<
                u64,
                crate::primitive::Within<100, 200>,
                super::super::test_support::PredSchema,
            >;
            let cfg = || Config { cases: 16, failure_persistence: None, ..Config::default() };
            let saw_gt_one_interval = core::cell::Cell::new(false);
            TestRunner::new(cfg())
                .run(&int_domain_strategy::<DomU8>(), |v| {
                    assert!((1..=10).contains(v.as_inner()));
                    saw_gt_one_interval.set(saw_gt_one_interval.get() | (*v.as_inner() > 1));
                    assert_ne!(alloc::format!("{v:?}"), "");
                    let r = DomU8::from_refined(v.into_refined());
                    assert!((1..=10).contains(r.as_refined().as_inner()));
                    assert!((1..=10).contains(&r.into_inner()));
                    Ok(())
                })
                .unwrap();
            assert!(saw_gt_one_interval.get());
            let saw_gt_one_opaque = core::cell::Cell::new(false);
            TestRunner::new(cfg())
                .run(&int_domain_strategy::<OpaqueIntU8>(), |v| {
                    assert!((1..=5).contains(v.as_inner()));
                    saw_gt_one_opaque.set(saw_gt_one_opaque.get() | (*v.as_inner() > 1));
                    let r = OpaqueIntU8::from_refined(v.into_refined());
                    assert!((1..=5).contains(r.as_refined().as_inner()));
                    assert!((1..=5).contains(&r.into_inner()));
                    Ok(())
                })
                .unwrap();
            assert!(saw_gt_one_opaque.get());
            // Interval disjoint from (-1..=1) kills `int_bounds_from_schema -> (-1, 1)` and match arm deletion.
            TestRunner::new(cfg())
                .run(&int_domain_strategy::<HighBand>(), |v| {
                    assert!((100..=200).contains(v.as_inner()));
                    Ok(())
                })
                .unwrap();
        }
    }

    mod str_domain_strategy {
        use proptest::test_runner::{Config, TestRunner};

        use super::super::str_domain_strategy;
        use super::super::test_support::{
            AsciiBoundedStr, BothBoundedOptStr, ByteBoundedStr, EmptyCharsetStr, OpaqueSchemaStr,
            UnboundedNonEmptyStr,
        };
        use crate::kernel::DomainType;

        #[test]
        fn generates_admissible_strings_across_all_schema_shapes() {
            let cfg = || Config { cases: 16, failure_persistence: None, ..Config::default() };
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<AsciiBoundedStr>(), |s| {
                    assert!((2..=4).contains(&s.as_inner().len()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<ByteBoundedStr>(), |s| {
                    assert!((1..=6).contains(&s.as_inner().len()));
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<BothBoundedOptStr>(), |s| {
                    assert!(s.as_inner().len() <= 4);
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<UnboundedNonEmptyStr>(), |s| {
                    assert_ne!(s.as_inner(), "");
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<EmptyCharsetStr>(), |s| {
                    assert_eq!(s.as_inner(), "");
                    let r = EmptyCharsetStr::from_refined(s.into_refined());
                    assert_eq!(r.as_refined().as_inner(), "");
                    assert_eq!(r.into_inner(), "");
                    Ok(())
                })
                .unwrap();
            TestRunner::new(cfg())
                .run(&str_domain_strategy::<OpaqueSchemaStr>(), |s| {
                    assert_ne!(s.as_inner(), "");
                    Ok(())
                })
                .unwrap();
        }
    }

    mod str_domain_strategy_with_lens {
        use proptest::test_runner::{Config, TestRunner};

        use super::super::str_domain_strategy_with_lens;
        use super::super::test_support::UnboundedNonEmptyStr;
        use crate::kernel::DomainType;

        #[test]
        fn filters_valid_lengths_and_falls_back_when_none_match_schema() {
            let cfg = || Config { cases: 16, failure_persistence: None, ..Config::default() };
            // UnboundedNonEmptyStr has schema range lo=1, hi=17:
            // 0 fails `len >= lo`, 20 fails `len <= hi`, 2 matches.
            TestRunner::new(cfg())
                .run(&str_domain_strategy_with_lens::<UnboundedNonEmptyStr>(&[0, 2, 20]), |s| {
                    assert_eq!(s.as_inner().len(), 2);
                    Ok(())
                })
                .unwrap();
            // Length 20 exceeds default hi=17, exercising the empty-filtered-lens fallback.
            TestRunner::new(cfg())
                .run(&str_domain_strategy_with_lens::<UnboundedNonEmptyStr>(&[20]), |s| {
                    assert_eq!(s.as_inner().len(), 20);
                    Ok(())
                })
                .unwrap();
        }
    }

    mod normal_relative_path_strategy {
        use proptest::test_runner::{Config, TestRunner};

        use super::super::normal_relative_path_strategy;
        use super::super::test_support::RelPathStr;
        use crate::kernel::DomainType;

        #[test]
        fn generates_valid_normal_relative_paths() {
            let mut runner = TestRunner::new(Config {
                cases: 16,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&normal_relative_path_strategy::<RelPathStr>(), |path| {
                    let s = path.as_inner();
                    assert_ne!(s, "");
                    assert!(!s.starts_with('/'));
                    assert!(!s.contains(".."));
                    Ok(())
                })
                .unwrap();
        }
    }

    mod closed_set_strategy {
        use proptest::test_runner::{Config, TestRunner};

        use super::super::closed_set_strategy;
        use super::super::test_support::TestTier;
        use crate::primitive::ClosedSet;

        #[test]
        fn generates_all_closed_set_members() {
            assert_eq!(TestTier::Free.index(), 0);
            assert_eq!(TestTier::Pro.index(), 1);
            assert_eq!(TestTier::Free.as_str(), "free");
            assert_eq!(TestTier::Pro.as_str(), "pro");
            let mut runner = TestRunner::new(Config {
                cases: 16,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&closed_set_strategy::<TestTier>(), |tier| {
                    assert!(TestTier::members().contains(&tier));
                    Ok(())
                })
                .unwrap();
        }
    }

    mod string {
        pub mod boundary_probe {
            pub mod assert_domain_boundaries {
                use alloc::string::String;

                use super::super::super::super::BoundaryProbe;
                use super::super::super::super::test_support::{
                    AsciiBoundedStr, BothBoundedOptStr, ByteBoundedStr, EmptyCharsetStr,
                    OpaqueSchemaStr, RelPathStr, UnboundedNonEmptyStr,
                };

                #[test]
                fn probes_bounded_unbounded_empty_and_opaque_string_domains() {
                    String::assert_domain_boundaries::<AsciiBoundedStr>();
                    String::assert_domain_boundaries::<ByteBoundedStr>();
                    String::assert_domain_boundaries::<BothBoundedOptStr>();
                    String::assert_domain_boundaries::<UnboundedNonEmptyStr>();
                    String::assert_domain_boundaries::<EmptyCharsetStr>();
                    String::assert_domain_boundaries::<RelPathStr>();
                    String::assert_domain_boundaries::<OpaqueSchemaStr>();
                }

                #[test]
                #[should_panic(expected = "must be accepted")]
                fn panics_when_string_domain_contradicts_its_schema() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AlwaysRejectStr;
                    impl Predicate<String> for AlwaysRejectStr {
                        type Error = ();
                        fn check(_value: &String) -> Result<(), ()> {
                            Err(())
                        }
                    }
                    impl PredicateSchema<String> for AlwaysRejectStr {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(4),
                                min_bytes: 1,
                                max_bytes: Some(4),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<TestDom<String, AlwaysRejectStr, PredSchema>>(
                    );
                }

                #[test]
                #[should_panic(expected = "min - 1 must be rejected")]
                fn panics_when_string_domain_accepts_below_min() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AcceptsEmptyPred;
                    impl Predicate<String> for AcceptsEmptyPred {
                        type Error = ();
                        fn check(_value: &String) -> Result<(), ()> {
                            Ok(())
                        }
                    }
                    impl PredicateSchema<String> for AcceptsEmptyPred {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(4),
                                min_bytes: 1,
                                max_bytes: Some(4),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<TestDom<String, AcceptsEmptyPred, PredSchema>>(
                    );
                }

                #[test]
                #[should_panic(expected = "max + 1 must be rejected")]
                fn panics_when_string_domain_accepts_above_max() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AcceptsOverMaxPred;
                    impl Predicate<String> for AcceptsOverMaxPred {
                        type Error = ();
                        fn check(value: &String) -> Result<(), ()> {
                            if value.is_empty() { Err(()) } else { Ok(()) }
                        }
                    }
                    impl PredicateSchema<String> for AcceptsOverMaxPred {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(3),
                                min_bytes: 1,
                                max_bytes: Some(3),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<
                        TestDom<String, AcceptsOverMaxPred, PredSchema>,
                    >();
                }
            }
        }
    }

    mod assert_boundaries {
        use alloc::vec::Vec;
        use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

        use super::super::assert_boundaries;
        use super::super::test_support::{
            AsciiBoundedStr, DomI8, DomI16, DomI32, DomI64, DomI128, DomIsize, DomU8, DomU16,
            DomU32, DomU64, DomUsize, MaxCeilU8, OpaqueIntU8, ZeroFloorU8,
        };
        use crate::algebra::Schema;
        use crate::kernel::{DomainType, Predicate, Refined, Value};

        static UNIT_SEEN: [AtomicI32; 8] = [const { AtomicI32::new(0) }; 8];
        static UNIT_LEN: AtomicUsize = AtomicUsize::new(0);

        struct UnitRecordPred;

        impl Predicate<i32> for UnitRecordPred {
            type Error = ();

            fn check(value: &i32) -> Result<(), ()> {
                let idx = UNIT_LEN.fetch_add(1, Ordering::Relaxed);
                UNIT_SEEN[idx % UNIT_SEEN.len()].store(*value, Ordering::Relaxed);
                if (10..=20).contains(value) { Ok(()) } else { Err(()) }
            }
        }

        #[derive(Debug)]
        struct RecordingInt(Refined<i32, UnitRecordPred>);

        impl Value for RecordingInt {}

        impl DomainType for RecordingInt {
            type Raw = i32;
            type Predicate = UnitRecordPred;
            type Error = ();

            fn try_new(value: i32) -> Result<Self, ()> {
                Refined::try_new(value).map(Self)
            }
            fn as_inner(&self) -> &i32 {
                self.0.as_inner()
            }
            fn into_inner(self) -> i32 {
                self.0.into_inner()
            }
            fn as_refined(&self) -> &Refined<i32, UnitRecordPred> {
                &self.0
            }
            fn into_refined(self) -> Refined<i32, UnitRecordPred> {
                self.0
            }
            fn from_refined(refined: Refined<i32, UnitRecordPred>) -> Self {
                Self(refined)
            }
            fn schema() -> Schema {
                Schema::IntInterval { min: 10, max: 20 }
            }
        }

        #[test]
        fn assert_int_boundaries_probes_exact_midpoint_and_neighbors() {
            UNIT_LEN.store(0, Ordering::Relaxed);
            assert_boundaries::<RecordingInt>();
            let len = UNIT_LEN.load(Ordering::Relaxed);
            let seen: Vec<i32> = (0..len).map(|i| UNIT_SEEN[i].load(Ordering::Relaxed)).collect();
            assert_eq!(seen, alloc::vec![10, 20, 15, 9, 21]);
            let sample = RecordingInt::try_new(12).unwrap();
            assert_eq!(*sample.as_inner(), 12);
            assert_eq!(*sample.as_refined().as_inner(), 12);
            let rebuilt = RecordingInt::from_refined(sample.into_refined());
            assert_eq!(rebuilt.into_inner(), 12);
        }

        #[test]
        fn probes_all_integer_widths_carrier_edges_opaque_and_strings() {
            assert_boundaries::<DomI8>();
            assert_boundaries::<DomI16>();
            assert_boundaries::<DomI32>();
            assert_boundaries::<DomI64>();
            assert_boundaries::<DomI128>();
            assert_boundaries::<DomIsize>();
            assert_boundaries::<DomU8>();
            assert_boundaries::<DomU16>();
            assert_boundaries::<DomU32>();
            assert_boundaries::<DomU64>();
            assert_boundaries::<DomUsize>();
            assert_boundaries::<ZeroFloorU8>();
            assert_boundaries::<MaxCeilU8>();
            assert_boundaries::<OpaqueIntU8>();
            assert_boundaries::<AsciiBoundedStr>();
        }
    }

    mod prop_total {
        use core::cell::Cell;

        use super::super::test_support::DomU8;
        use super::super::{int_domain_strategy, prop_total};
        use crate::kernel::DomainType;

        #[test]
        fn executes_check_across_generated_samples() {
            let count = Cell::new(0usize);
            prop_total(int_domain_strategy::<DomU8>(), |v| {
                assert!((1..=10).contains(v.as_inner()));
                count.set(count.get() + 1);
            });
            assert_eq!(count.get(), 64);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod int_domain_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::int_domain_strategy;
        use super::super::test_support::{DomU8, OpaqueIntU8};
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_values_always_satisfy_domain_invariant(cases in 4_u32..=8_u32) {
                type HighBand = super::super::test_support::TestDom<
                    u64,
                    crate::primitive::Within<100, 200>,
                    super::super::test_support::PredSchema,
                >;
                let cfg = || Config {
                    cases,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg()).run(&int_domain_strategy::<HighBand>(), |v| {
                    prop_assert!((100..=200).contains(v.as_inner()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&int_domain_strategy::<DomU8>(), |v| {
                    prop_assert!((1..=10).contains(v.as_inner()));
                    Ok(())
                }).unwrap();
                let saw_gt_one_opaque = core::cell::Cell::new(false);
                TestRunner::new(Config { cases: 16, failure_persistence: None, ..Config::default() })
                    .run(&int_domain_strategy::<OpaqueIntU8>(), |v| {
                        prop_assert!((1..=5).contains(v.as_inner()));
                        saw_gt_one_opaque.set(saw_gt_one_opaque.get() | (*v.as_inner() > 1));
                        Ok(())
                    })
                    .unwrap();
                prop_assert!(saw_gt_one_opaque.get());
            }
        }
    }

    mod str_domain_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::str_domain_strategy;
        use super::super::test_support::{
            AsciiBoundedStr, BothBoundedOptStr, ByteBoundedStr, EmptyCharsetStr, OpaqueSchemaStr,
            UnboundedNonEmptyStr,
        };
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_strings_satisfy_schema_across_all_variants(cases in 1_u32..=2_u32) {
                let cfg = || Config {
                    cases,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg()).run(&str_domain_strategy::<AsciiBoundedStr>(), |s| {
                    prop_assert!((2..=4).contains(&s.as_inner().len()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<ByteBoundedStr>(), |s| {
                    prop_assert!((1..=6).contains(&s.as_inner().len()));
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<BothBoundedOptStr>(), |s| {
                    prop_assert!(s.as_inner().len() <= 4);
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<UnboundedNonEmptyStr>(), |s| {
                    prop_assert!(!s.as_inner().is_empty());
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<EmptyCharsetStr>(), |s| {
                    prop_assert!(s.as_inner().is_empty());
                    Ok(())
                }).unwrap();
                TestRunner::new(cfg()).run(&str_domain_strategy::<OpaqueSchemaStr>(), |s| {
                    prop_assert!(!s.as_inner().is_empty());
                    Ok(())
                }).unwrap();
            }
        }
    }

    mod str_domain_strategy_with_lens {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::str_domain_strategy_with_lens;
        use super::super::test_support::UnboundedNonEmptyStr;
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_strings_match_allowed_or_fallback_lengths(cases in 1_u32..=2_u32) {
                let cfg = || Config {
                    cases,
                    failure_persistence: None,
                    ..Config::default()
                };
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_with_lens::<UnboundedNonEmptyStr>(&[0, 2, 20]), |s| {
                        prop_assert_eq!(s.as_inner().len(), 2);
                        Ok(())
                    })
                    .unwrap();
                TestRunner::new(cfg())
                    .run(&str_domain_strategy_with_lens::<UnboundedNonEmptyStr>(&[20]), |s| {
                        prop_assert_eq!(s.as_inner().len(), 20);
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }

    mod normal_relative_path_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::normal_relative_path_strategy;
        use super::super::test_support::RelPathStr;
        use crate::kernel::DomainType;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_paths_are_non_empty_and_relative(cases in 1_u32..=2_u32) {
                let mut runner = TestRunner::new(Config {
                    cases,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner.run(&normal_relative_path_strategy::<RelPathStr>(), |path| {
                    let s = path.as_inner();
                    prop_assert!(!s.is_empty());
                    prop_assert!(!s.starts_with('/'));
                    Ok(())
                }).unwrap();
            }
        }
    }

    mod closed_set_strategy {
        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};

        use super::super::closed_set_strategy;
        use super::super::test_support::TestTier;
        use crate::primitive::ClosedSet;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn sampled_values_belong_to_closed_set(cases in 1_u32..=4_u32) {
                let mut runner = TestRunner::new(Config {
                    cases,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner.run(&closed_set_strategy::<TestTier>(), |tier| {
                    prop_assert!(TestTier::members().contains(&tier));
                    Ok(())
                }).unwrap();
            }
        }
    }

    mod string {
        pub mod boundary_probe {
            pub mod assert_domain_boundaries {
                use alloc::string::String;

                use proptest::prelude::*;

                use super::super::super::super::BoundaryProbe;
                use super::super::super::super::test_support::{
                    AsciiBoundedStr, BothBoundedOptStr, ByteBoundedStr, EmptyCharsetStr,
                    OpaqueSchemaStr, RelPathStr, UnboundedNonEmptyStr,
                };

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn string_boundary_probe_holds_across_all_schema_variants(_seed in 0_u8..=8_u8) {
                        String::assert_domain_boundaries::<AsciiBoundedStr>();
                        String::assert_domain_boundaries::<ByteBoundedStr>();
                        String::assert_domain_boundaries::<BothBoundedOptStr>();
                        String::assert_domain_boundaries::<UnboundedNonEmptyStr>();
                        String::assert_domain_boundaries::<EmptyCharsetStr>();
                        String::assert_domain_boundaries::<RelPathStr>();
                        String::assert_domain_boundaries::<OpaqueSchemaStr>();
                    }
                }
                #[test]
                #[should_panic(expected = "must be accepted")]
                fn panics_when_proptest_string_domain_contradicts_schema() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AlwaysRejectPropStr;
                    impl Predicate<String> for AlwaysRejectPropStr {
                        type Error = ();
                        fn check(_value: &String) -> Result<(), ()> {
                            Err(())
                        }
                    }
                    impl PredicateSchema<String> for AlwaysRejectPropStr {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(4),
                                min_bytes: 1,
                                max_bytes: Some(4),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<
                        TestDom<String, AlwaysRejectPropStr, PredSchema>,
                    >();
                }

                #[test]
                #[should_panic(expected = "min - 1 must be rejected")]
                fn panics_when_proptest_string_domain_accepts_below_min() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AcceptsEmptyPropPred;
                    impl Predicate<String> for AcceptsEmptyPropPred {
                        type Error = ();
                        fn check(_value: &String) -> Result<(), ()> {
                            Ok(())
                        }
                    }
                    impl PredicateSchema<String> for AcceptsEmptyPropPred {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(4),
                                min_bytes: 1,
                                max_bytes: Some(4),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<
                        TestDom<String, AcceptsEmptyPropPred, PredSchema>,
                    >();
                }

                #[test]
                #[should_panic(expected = "max + 1 must be rejected")]
                fn panics_when_proptest_string_domain_accepts_above_max() {
                    use super::super::super::super::test_support::{PredSchema, TestDom};
                    use crate::algebra::{CharSet, PredicateSchema, Schema};
                    use crate::kernel::Predicate;

                    struct AcceptsOverMaxPropPred;
                    impl Predicate<String> for AcceptsOverMaxPropPred {
                        type Error = ();
                        fn check(value: &String) -> Result<(), ()> {
                            if value.is_empty() { Err(()) } else { Ok(()) }
                        }
                    }
                    impl PredicateSchema<String> for AcceptsOverMaxPropPred {
                        fn schema() -> Schema {
                            Schema::Str {
                                min_chars: 1,
                                max_chars: Some(3),
                                min_bytes: 1,
                                max_bytes: Some(3),
                                charset: CharSet::ASCII_LOWERCASE,
                                opaque: false,
                            }
                        }
                    }

                    String::assert_domain_boundaries::<
                        TestDom<String, AcceptsOverMaxPropPred, PredSchema>,
                    >();
                }
            }
        }
    }

    mod assert_boundaries {
        use alloc::vec::Vec;
        use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

        use proptest::prelude::*;

        use super::super::assert_boundaries;
        use super::super::test_support::{
            AsciiBoundedStr, DomI8, DomI16, DomI32, DomI64, DomI128, DomIsize, DomU8, DomU16,
            DomU32, DomU64, DomUsize, MaxCeilU8, OpaqueIntU8, ZeroFloorU8,
        };
        use crate::algebra::Schema;
        use crate::kernel::{DomainType, Predicate, Refined, Value};

        static PROP_MIN: AtomicI32 = AtomicI32::new(0);
        static PROP_MAX: AtomicI32 = AtomicI32::new(0);
        static PROP_SEEN: [AtomicI32; 8] = [const { AtomicI32::new(0) }; 8];
        static PROP_LEN: AtomicUsize = AtomicUsize::new(0);

        struct PropRecordPred;

        impl Predicate<i32> for PropRecordPred {
            type Error = ();

            fn check(value: &i32) -> Result<(), ()> {
                let idx = PROP_LEN.fetch_add(1, Ordering::Relaxed);
                PROP_SEEN[idx % PROP_SEEN.len()].store(*value, Ordering::Relaxed);
                let min = PROP_MIN.load(Ordering::Relaxed);
                let max = PROP_MAX.load(Ordering::Relaxed);
                if (min..=max).contains(value) { Ok(()) } else { Err(()) }
            }
        }

        #[derive(Debug)]
        struct PropRecordingInt(Refined<i32, PropRecordPred>);

        impl Value for PropRecordingInt {}

        impl DomainType for PropRecordingInt {
            type Raw = i32;
            type Predicate = PropRecordPred;
            type Error = ();

            fn try_new(value: i32) -> Result<Self, ()> {
                Refined::try_new(value).map(Self)
            }
            fn as_inner(&self) -> &i32 {
                self.0.as_inner()
            }
            fn into_inner(self) -> i32 {
                self.0.into_inner()
            }
            fn as_refined(&self) -> &Refined<i32, PropRecordPred> {
                &self.0
            }
            fn into_refined(self) -> Refined<i32, PropRecordPred> {
                self.0
            }
            fn from_refined(refined: Refined<i32, PropRecordPred>) -> Self {
                Self(refined)
            }
            fn schema() -> Schema {
                Schema::IntInterval {
                    min: i128::from(PROP_MIN.load(Ordering::Relaxed)),
                    max: i128::from(PROP_MAX.load(Ordering::Relaxed)),
                }
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn probes_midpoint_and_all_carrier_boundaries(
                min in -1000_i32..=0_i32,
                span in 0_i32..=1000_i32,
            ) {
                let max = min + span;
                PROP_MIN.store(min, Ordering::Relaxed);
                PROP_MAX.store(max, Ordering::Relaxed);
                PROP_LEN.store(0, Ordering::Relaxed);
                assert_boundaries::<PropRecordingInt>();
                let len = PROP_LEN.load(Ordering::Relaxed);
                let seen: Vec<i32> = (0..len).map(|i| PROP_SEEN[i].load(Ordering::Relaxed)).collect();
                let mid = min + (max - min) / 2;
                prop_assert_eq!(seen, alloc::vec![min, max, mid, min - 1, max + 1]);
                let sample = PropRecordingInt::try_new(min).unwrap();
                prop_assert_eq!(*sample.as_inner(), min);
                prop_assert_eq!(*sample.as_refined().as_inner(), min);
                let rebuilt = PropRecordingInt::from_refined(sample.into_refined());
                prop_assert_eq!(rebuilt.into_inner(), min);

                assert_boundaries::<DomI8>();
                assert_boundaries::<DomI16>();
                assert_boundaries::<DomI32>();
                assert_boundaries::<DomI64>();
                assert_boundaries::<DomI128>();
                assert_boundaries::<DomIsize>();
                assert_boundaries::<DomU8>();
                assert_boundaries::<DomU16>();
                assert_boundaries::<DomU32>();
                assert_boundaries::<DomU64>();
                assert_boundaries::<DomUsize>();
                assert_boundaries::<ZeroFloorU8>();
                assert_boundaries::<MaxCeilU8>();
                assert_boundaries::<OpaqueIntU8>();
                assert_boundaries::<AsciiBoundedStr>();
            }
        }
    }

    mod prop_total {
        use proptest::prelude::*;

        use super::super::prop_total;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_check_for_any_constant_strategy(val in any::<u16>()) {
                let count = core::cell::Cell::new(0_usize);
                prop_total(proptest::strategy::Just(val), |sample| {
                    assert_eq!(sample, val);
                    count.set(count.get() + 1);
                });
                prop_assert!(count.get() >= 64);
            }
        }
    }
}

//! Bounded multi-error validation reports for `#[verin::model]` `try_new_all`.

use alloc::vec::Vec;
use core::error::Error;
use core::fmt::{self, Display, Formatter};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

use crate::kernel::Refined;
use crate::primitive::AtLeast;

/// Default upper bound on errors collected by `try_new_all`.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub const DEFAULT_MAX_REPORT_ERRORS: usize = 64;

/// Bounded, non-empty list of validation errors returned by `try_new_all`.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationReport<E> {
    errors: Vec<E>,
    truncated: bool,
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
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

/// Bounded collector used by `#[verin::model]` `try_new_all` implementations.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug)]
pub struct ValidationCollector<E> {
    errors: Vec<E>,
    limit: Refined<usize, AtLeast<1>>,
    truncated: bool,
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<E> ValidationCollector<E> {
    /// Create a collector with a pre-refined positive error limit (`>= 1`).
    #[inline]
    #[must_use]
    pub const fn with_refined_limit(limit: Refined<usize, AtLeast<1>>) -> Self {
        Self { errors: Vec::new(), limit, truncated: false }
    }

    /// Create a collector storing at most `limit.max(1)` errors (effective
    /// minimum of `1`, so `0` clamps to `1`).
    #[inline]
    #[must_use]
    pub fn with_limit(limit: usize) -> Self {
        const ONE: Refined<usize, AtLeast<1>> = match Refined::<usize, AtLeast<1>>::const_try_new(1)
        {
            Ok(v) => v,
            Err(_) => panic!("1 >= 1"),
        };
        let refined = match Refined::<usize, AtLeast<1>>::const_try_new(limit) {
            Ok(v) => v,
            Err(_) => ONE,
        };
        Self::with_refined_limit(refined)
    }

    /// Record an error while fewer than `limit` errors are retained, or drop
    /// it and mark the report truncated once an error arrives past `limit`.
    #[inline]
    pub fn push(&mut self, err: E) {
        if self.errors.len() < *self.limit.as_inner() {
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

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Default upper bound on errors collected by `try_new_all`.
    pub const DEFAULT_MAX_REPORT_ERRORS: usize = 64;

    /// Bounded, non-empty list of validation errors returned by `try_new_all`.
    #[derive(Debug, PartialEq, Eq)]
    pub struct ValidationReport<E> {
        errors: Vec<E>,
        truncated: bool,
    }

    impl<E: Clone> Clone for ValidationReport<E> {
        fn clone(&self) -> (out: Self)
            ensures
                out@.len() == self@.len(),
                out@.len() >= 1,
                out.spec_is_truncated() == self.spec_is_truncated(),
                forall|j: int| 0 <= j && j < self@.len() ==>
                    vstd::pervasive::cloned(#[trigger] self@[j], out@[j]),
        {
            proof {
                use_type_invariant(self);
            }
            let mut cloned: Vec<E> = Vec::new();
            let n = self.errors.len();
            let mut i: usize = 0;
            while i < n
                invariant
                    0 <= i <= n,
                    n == self.errors@.len(),
                    cloned@.len() == i as int,
                    forall|j: int| 0 <= j && j < i ==>
                        vstd::pervasive::cloned(#[trigger] self.errors@[j], cloned@[j]),
                decreases n - i,
            {
                cloned.push(self.errors[i].clone());
                i += 1;
            }
            Self { errors: cloned, truncated: self.truncated }
        }
    }

    impl<E> View for ValidationReport<E> {
        type V = Seq<E>;

        closed spec fn view(&self) -> Seq<E> {
            self.errors@
        }
    }

    impl<E> ValidationReport<E> {
        #[verifier::type_invariant]
        spec fn inv(self) -> bool {
            self.errors@.len() >= 1
        }

        /// Ghost accessor for whether additional errors were truncated.
        pub closed spec fn spec_is_truncated(self) -> bool {
            self.truncated
        }

        /// Borrow the collected validation errors (proved non-empty).
        #[inline]
        #[must_use]
        pub fn errors(&self) -> (out: &[E])
            ensures
                out@ == self@,
                out@.len() >= 1,
        {
            proof {
                use_type_invariant(self);
            }
            self.errors.as_slice()
        }

        /// Returns `true` if additional errors were omitted because the cap was
        /// reached.
        #[inline]
        #[must_use]
        pub const fn is_truncated(&self) -> (out: bool)
            ensures
                out == self.spec_is_truncated(),
        {
            self.truncated
        }

        /// Consume the report and return the underlying error vector (proved non-empty).
        #[inline]
        #[must_use]
        pub fn into_errors(self) -> (out: Vec<E>)
            ensures
                out@ == self@,
                out@.len() >= 1,
        {
            proof {
                use_type_invariant(&self);
            }
            self.errors
        }
    }

    /// Bounded collector used by `#[verin::model]` `try_new_all` implementations.
    #[derive(Debug)]
    pub struct ValidationCollector<E> {
        errors: Vec<E>,
        limit: Refined<usize, AtLeast<1>>,
        truncated: bool,
    }

    impl<E> View for ValidationCollector<E> {
        type V = Seq<E>;

        closed spec fn view(&self) -> Seq<E> {
            self.errors@
        }
    }

    impl<E> ValidationCollector<E> {
        /// Ghost positive capacity bound (`>= 1`).
        pub closed spec fn spec_limit(self) -> int {
            self.limit.spec_inner() as int
        }

        /// Ghost truncation flag.
        pub closed spec fn spec_truncated(self) -> bool {
            self.truncated
        }

        /// Well-formedness invariant maintained across every collector operation.
        pub closed spec fn spec_wf(self) -> bool {
            self.limit.spec_inner() >= 1
                && self.errors@.len() <= self.limit.spec_inner() as int
                && (self.truncated ==> self.errors@.len() == self.limit.spec_inner() as int)
        }

        /// Create a collector with a pre-refined positive error limit (`>= 1`).
        #[inline]
        #[must_use]
        pub const fn with_refined_limit(limit: Refined<usize, AtLeast<1>>) -> (out: Self)
            requires
                limit.spec_inner() >= 1,
            ensures
                out.spec_wf(),
                out@ == Seq::<E>::empty(),
                out.spec_limit() == limit.spec_inner() as int,
                !out.spec_truncated(),
        {
            Self { errors: Vec::new(), limit, truncated: false }
        }

        /// Create a collector storing at most `limit.max(1)` errors (effective
    /// minimum of `1`, so `0` clamps to `1`).
        #[inline]
        #[must_use]
        pub fn with_limit(limit: usize) -> (out: Self)
            ensures
                out.spec_wf(),
                out@ == Seq::<E>::empty(),
                out.spec_limit() == if limit >= 1 { limit as int } else { 1int },
                !out.spec_truncated(),
        {
            let refined = match Refined::<usize, AtLeast<1>>::const_try_new(limit) {
                Ok(v) => v,
                Err(_) => match Refined::<usize, AtLeast<1>>::const_try_new(1) {
                    Ok(v) => v,
                    Err(_) => {
                        proof {
                            assert(false);
                        }
                        vstd::pervasive::unreached()
                    }
                },
            };
            Self::with_refined_limit(refined)
        }

        /// Record an error while fewer than `limit` errors are retained, or drop
    /// it and mark the report truncated once an error arrives past `limit`.
        #[inline]
        pub fn push(&mut self, err: E)
            requires
                old(self).spec_wf(),
            ensures
                final(self).spec_wf(),
                final(self).spec_limit() == old(self).spec_limit(),
                old(self)@.len() < old(self).spec_limit() ==> (
                    final(self)@ == old(self)@.push(err)
                    && final(self).spec_truncated() == old(self).spec_truncated()
                ),
                old(self)@.len() == old(self).spec_limit() ==> (
                    final(self)@ == old(self)@
                    && final(self).spec_truncated()
                ),
        {
            if self.errors.len() < *self.limit.as_inner() {
                self.errors.push(err);
            } else {
                self.truncated = true;
            }
        }

        /// Returns `true` if no errors have been collected yet.
        #[inline]
        #[must_use]
        pub fn is_empty(&self) -> (out: bool)
            ensures
                out == (self@.len() == 0),
        {
            self.errors.len() == 0
        }

        /// Convert collected errors into a [`ValidationReport`] when non-empty.
        #[inline]
        #[must_use]
        pub fn into_report(self) -> (out: Option<ValidationReport<E>>)
            requires
                self.spec_wf(),
            ensures
                out.is_none() <==> (self@.len() == 0),
                out matches Some(r) ==> (
                    r@ == self@
                    && r@.len() >= 1
                    && r@.len() <= self.spec_limit()
                    && r.spec_is_truncated() == self.spec_truncated()
                ),
        {
            if self.errors.len() == 0 {
                None
            } else {
                Some(ValidationReport { errors: self.errors, truncated: self.truncated })
            }
        }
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::format;
    use alloc::vec;
    use core::fmt::{self, Display, Formatter, Write};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ItemErr(u8);

    impl Display for ItemErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "err#{}", self.0)
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    struct NonCloneErr(u8);

    struct FailAt {
        fail_on: usize,
        calls: usize,
    }
    impl FailAt {
        fn new(fail_on: usize) -> Self {
            Self { fail_on, calls: 0 }
        }
    }
    impl Write for FailAt {
        fn write_str(&mut self, _s: &str) -> fmt::Result {
            let idx = self.calls;
            self.calls += 1;
            if idx < self.fail_on { Ok(()) } else { Err(fmt::Error) }
        }
    }

    mod validation_collector {
        mod into_report {
            use super::super::{ItemErr, ValidationCollector};

            #[test]
            fn returns_none_when_empty_and_some_when_populated() {
                let empty = ValidationCollector::<ItemErr>::with_limit(2);
                assert!(empty.into_report().is_none());

                let mut populated = ValidationCollector::<ItemErr>::with_limit(2);
                populated.push(ItemErr(1));
                let report = populated.into_report().unwrap();
                assert_eq!(report.errors(), &[ItemErr(1)]);
                assert!(!report.is_truncated());
            }
        }

        mod is_empty {
            use super::super::{ItemErr, ValidationCollector};

            #[test]
            fn reflects_whether_any_error_was_pushed() {
                let mut collector = ValidationCollector::<ItemErr>::with_limit(2);
                assert!(collector.is_empty());
                collector.push(ItemErr(1));
                assert!(!collector.is_empty());
            }
        }

        mod push {
            use super::super::{ItemErr, ValidationCollector};

            #[test]
            fn stores_up_to_limit_and_preserves_interior_order_on_overflow() {
                let mut collector = ValidationCollector::<ItemErr>::with_limit(4);
                for i in 1..=7 {
                    collector.push(ItemErr(i));
                }
                let report = collector.into_report().unwrap();
                assert_eq!(report.errors(), &[ItemErr(1), ItemErr(2), ItemErr(3), ItemErr(4)]);
                assert!(report.is_truncated());
            }
        }

        mod with_limit {
            use super::super::{ItemErr, ValidationCollector};

            #[test]
            fn clamps_zero_to_one_and_preserves_positive_limits_above_eight_and_sixty_four() {
                let mut zero = ValidationCollector::<ItemErr>::with_limit(0);
                zero.push(ItemErr(1));
                zero.push(ItemErr(2));
                let report = zero.into_report().unwrap();
                assert_eq!(report.errors(), &[ItemErr(1)]);
                assert!(report.is_truncated());

                for cap in [1_usize, 8, 9, 64, 65] {
                    let mut exact = ValidationCollector::<ItemErr>::with_limit(cap);
                    for i in 0..cap {
                        exact.push(ItemErr(u8::try_from(i).unwrap()));
                    }
                    let rep_exact = exact.into_report().unwrap();
                    assert_eq!(rep_exact.errors().len(), cap);
                    assert!(!rep_exact.is_truncated());

                    let mut over = ValidationCollector::<ItemErr>::with_limit(cap);
                    for i in 0..=cap {
                        over.push(ItemErr(u8::try_from(i).unwrap()));
                    }
                    let rep_over = over.into_report().unwrap();
                    assert_eq!(rep_over.errors().len(), cap);
                    assert!(rep_over.is_truncated());
                }
            }
        }

        mod with_refined_limit {
            use super::super::{AtLeast, ItemErr, Refined, ValidationCollector};

            #[test]
            fn uses_pre_refined_positive_limit_directly() {
                let cap = Refined::<usize, AtLeast<1>>::const_try_new(2).unwrap();
                let mut collector = ValidationCollector::<ItemErr>::with_refined_limit(cap);
                collector.push(ItemErr(1));
                collector.push(ItemErr(2));
                collector.push(ItemErr(3));
                let report = collector.into_report().unwrap();
                assert_eq!(report.errors(), &[ItemErr(1), ItemErr(2)]);
                assert!(report.is_truncated());
            }
        }
    }

    mod validation_report {
        mod display {
            mod fmt {
                use super::super::super::{FailAt, ItemErr, ValidationCollector, Write, format};

                #[test]
                fn formats_single_multi_truncated_and_propagates_write_errors() {
                    let mut single = ValidationCollector::<ItemErr>::with_limit(2);
                    single.push(ItemErr(1));
                    let rep_single = single.into_report().unwrap();
                    assert_eq!(format!("{rep_single}"), "validation failed with 1 error(s): err#1");

                    let mut trunc_single = ValidationCollector::<ItemErr>::with_limit(1);
                    trunc_single.push(ItemErr(1));
                    trunc_single.push(ItemErr(2));
                    let rep_trunc_single = trunc_single.into_report().unwrap();
                    assert_eq!(
                        format!("{rep_trunc_single}"),
                        "validation failed with 1 error(s): err#1 (truncated)"
                    );

                    let mut multi = ValidationCollector::<ItemErr>::with_limit(3);
                    multi.push(ItemErr(1));
                    multi.push(ItemErr(2));
                    multi.push(ItemErr(3));
                    let rep_multi = multi.into_report().unwrap();
                    assert_eq!(
                        format!("{rep_multi}"),
                        "validation failed with 3 error(s): err#1; err#2; err#3"
                    );

                    let mut trunc = ValidationCollector::<ItemErr>::with_limit(3);
                    trunc.push(ItemErr(1));
                    trunc.push(ItemErr(2));
                    trunc.push(ItemErr(3));
                    trunc.push(ItemErr(4));
                    let rep_trunc = trunc.into_report().unwrap();
                    assert_eq!(
                        format!("{rep_trunc}"),
                        "validation failed with 3 error(s): err#1; err#2; err#3 (truncated)"
                    );

                    // Count total write calls, then fail each step in turn and verify immediate Err + no subsequent writes.
                    let mut probe = FailAt::new(usize::MAX);
                    assert!(Write::write_fmt(&mut probe, format_args!("{rep_trunc}")).is_ok());
                    let total_writes = probe.calls;
                    assert!(total_writes >= 4);
                    for step in 0..total_writes {
                        let mut writer = FailAt::new(step);
                        assert!(
                            Write::write_fmt(&mut writer, format_args!("{rep_trunc}")).is_err()
                        );
                        assert_eq!(writer.calls, step + 1);
                    }
                    let mut ok_writer = FailAt::new(total_writes);
                    assert!(Write::write_fmt(&mut ok_writer, format_args!("{rep_trunc}")).is_ok());
                }
            }
        }

        mod errors {
            use super::super::{ItemErr, ValidationCollector};

            #[test]
            fn borrows_collected_errors_slice() {
                let mut collector = ValidationCollector::<ItemErr>::with_limit(4);
                collector.push(ItemErr(10));
                collector.push(ItemErr(20));
                let report = collector.into_report().unwrap();
                assert_eq!(report.errors(), &[ItemErr(10), ItemErr(20)]);
            }
        }

        mod into_errors {
            use super::super::{NonCloneErr, ValidationCollector, vec};

            #[test]
            fn returns_owned_error_vector_preserving_exact_and_truncated_sequences() {
                // Exact cap > 5 with non-Clone errors.
                let mut exact = ValidationCollector::<NonCloneErr>::with_limit(6);
                for i in 1..=6 {
                    exact.push(NonCloneErr(i));
                }
                let rep_exact = exact.into_report().unwrap();
                assert!(!rep_exact.is_truncated());
                assert_eq!(
                    rep_exact.into_errors(),
                    vec![
                        NonCloneErr(1),
                        NonCloneErr(2),
                        NonCloneErr(3),
                        NonCloneErr(4),
                        NonCloneErr(5),
                        NonCloneErr(6),
                    ]
                );

                // Truncated report retains exact full prefix including final retained element.
                let mut trunc = ValidationCollector::<NonCloneErr>::with_limit(4);
                for i in 10..=16 {
                    trunc.push(NonCloneErr(i));
                }
                let rep_trunc = trunc.into_report().unwrap();
                assert!(rep_trunc.is_truncated());
                assert_eq!(
                    rep_trunc.into_errors(),
                    vec![NonCloneErr(10), NonCloneErr(11), NonCloneErr(12), NonCloneErr(13)]
                );
            }
        }

        mod is_truncated {
            use super::super::{ItemErr, ValidationCollector};

            #[test]
            fn distinguishes_exact_and_truncated_reports() {
                let mut exact = ValidationCollector::<ItemErr>::with_limit(1);
                exact.push(ItemErr(1));
                assert!(!exact.into_report().unwrap().is_truncated());

                let mut truncated = ValidationCollector::<ItemErr>::with_limit(1);
                truncated.push(ItemErr(1));
                truncated.push(ItemErr(2));
                assert!(truncated.into_report().unwrap().is_truncated());
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    use alloc::format;
    use alloc::vec::Vec;
    use core::fmt::{self, Display, Formatter, Write};

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ItemErr(u8);

    impl Display for ItemErr {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "err#{}", self.0)
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    struct NonCloneErr(u8);

    struct FailAt {
        fail_on: usize,
        calls: usize,
    }
    impl FailAt {
        fn new(fail_on: usize) -> Self {
            Self { fail_on, calls: 0 }
        }
    }
    impl Write for FailAt {
        fn write_str(&mut self, _s: &str) -> fmt::Result {
            let idx = self.calls;
            self.calls += 1;
            if idx < self.fail_on { Ok(()) } else { Err(fmt::Error) }
        }
    }

    mod validation_collector {
        mod into_report {
            use proptest::prelude::*;

            use super::super::{ItemErr, ValidationCollector};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_none_iff_no_errors_pushed(
                    limit in 0_usize..6,
                    items in crate::boundary::testing::bounded_vec_strategy::<u8>(1, 7),
                ) {
                    let empty = ValidationCollector::<ItemErr>::with_limit(limit);
                    prop_assert!(empty.into_report().is_none());

                    let mut collector = ValidationCollector::<ItemErr>::with_limit(limit);
                    for v in &items {
                        collector.push(ItemErr(*v));
                    }
                    let report = collector.into_report().unwrap();
                    let cap = limit.max(1);
                    prop_assert_eq!(report.errors().len(), items.len().min(cap));
                    prop_assert_eq!(report.is_truncated(), items.len() > cap);
                }
            }
        }

        mod is_empty {
            use proptest::prelude::*;

            use super::super::{ItemErr, ValidationCollector};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn flips_from_true_to_false_on_first_push(limit in 0_usize..6, val in any::<u8>()) {
                    let mut collector = ValidationCollector::<ItemErr>::with_limit(limit);
                    prop_assert!(collector.is_empty());
                    collector.push(ItemErr(val));
                    prop_assert!(!collector.is_empty());
                }
            }
        }

        mod push {
            use proptest::prelude::*;

            use super::super::{ItemErr, ValidationCollector};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn caps_stored_errors_and_sets_truncated_on_overflow(
                    limit in 1_usize..4,
                    values in crate::boundary::testing::bounded_vec_strategy::<u8>(5, 8),
                ) {
                    let mut exact = ValidationCollector::<ItemErr>::with_limit(limit);
                    for &v in values.iter().take(limit) {
                        exact.push(ItemErr(v));
                    }
                    let exact_report = exact.into_report().unwrap();
                    prop_assert_eq!(exact_report.errors().len(), limit);
                    prop_assert!(!exact_report.is_truncated());

                    let mut collector = ValidationCollector::<ItemErr>::with_limit(limit);
                    for &v in &values {
                        collector.push(ItemErr(v));
                    }
                    let report = collector.into_report().unwrap();
                    prop_assert_eq!(report.errors().len(), limit);
                    prop_assert!(report.is_truncated());
                    for (slot, &expected) in report.errors().iter().zip(values.iter()) {
                        prop_assert_eq!(*slot, ItemErr(expected));
                    }
                }
            }
        }

        mod with_limit {
            use proptest::prelude::*;

            use super::super::{ItemErr, ValidationCollector};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn enforces_minimum_capacity_of_one(limit in 1_usize..6, v1 in any::<u8>(), v2 in any::<u8>()) {
                    let mut zero = ValidationCollector::<ItemErr>::with_limit(0);
                    zero.push(ItemErr(v1));
                    zero.push(ItemErr(v2));
                    let zrep = zero.into_report().unwrap();
                    prop_assert_eq!(zrep.errors(), &[ItemErr(v1)]);
                    prop_assert!(zrep.is_truncated());

                    let mut collector = ValidationCollector::<ItemErr>::with_limit(limit);
                    collector.push(ItemErr(v1));
                    collector.push(ItemErr(v2));
                    let report = collector.into_report().unwrap();
                    let expected_cap = limit.clamp(1, 2);
                    prop_assert_eq!(report.errors().len(), expected_cap);
                    prop_assert_eq!(report.is_truncated(), limit <= 1);
                }
            }
        }

        mod with_refined_limit {
            use proptest::prelude::*;

            use super::super::{AtLeast, ItemErr, Refined, ValidationCollector};
            use crate::primitive::Within;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn respects_pre_refined_capacity(
                    tight_cap in any::<Refined<usize, Within<1, 5>>>(),
                    values in crate::boundary::testing::bounded_vec_strategy::<u8>(1, 7),
                ) {
                    let limit = *tight_cap.as_inner();
                    let cap: Refined<usize, AtLeast<1>> = tight_cap.weaken();
                    let mut collector = ValidationCollector::<ItemErr>::with_refined_limit(cap);
                    for &v in &values {
                        collector.push(ItemErr(v));
                    }
                    let report = collector.into_report().unwrap();
                    prop_assert_eq!(report.errors().len(), values.len().min(limit));
                    prop_assert_eq!(report.is_truncated(), values.len() > limit);
                }
            }
        }
    }

    mod validation_report {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{FailAt, ItemErr, ValidationCollector, Write, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_errors_with_separator_truncation_and_write_error_propagation(
                        a in any::<u8>(),
                        b in any::<u8>(),
                        c in any::<u8>(),
                    ) {
                        let mut non_trunc = ValidationCollector::<ItemErr>::with_limit(2);
                        non_trunc.push(ItemErr(a));
                        non_trunc.push(ItemErr(b));
                        let rep_non_trunc = non_trunc.into_report().unwrap();
                        prop_assert_eq!(
                            format!("{rep_non_trunc}"),
                            format!("validation failed with 2 error(s): err#{a}; err#{b}")
                        );

                        let mut trunc = ValidationCollector::<ItemErr>::with_limit(3);
                        trunc.push(ItemErr(a));
                        trunc.push(ItemErr(b));
                        trunc.push(ItemErr(c));
                        trunc.push(ItemErr(a.wrapping_add(1)));
                        let rep_trunc = trunc.into_report().unwrap();
                        prop_assert_eq!(
                            format!("{rep_trunc}"),
                            format!(
                                "validation failed with 3 error(s): err#{a}; err#{b}; err#{c} (truncated)"
                            )
                        );

                        let mut trunc_single = ValidationCollector::<ItemErr>::with_limit(1);
                        trunc_single.push(ItemErr(a));
                        trunc_single.push(ItemErr(b));
                        let rep_trunc_single = trunc_single.into_report().unwrap();
                        prop_assert_eq!(
                            format!("{rep_trunc_single}"),
                            format!("validation failed with 1 error(s): err#{a} (truncated)")
                        );

                        let mut probe = FailAt::new(usize::MAX);
                        let probe_res = Write::write_fmt(&mut probe, format_args!("{rep_trunc}"));
                        prop_assert!(probe_res.is_ok());
                        for step in 0..probe.calls {
                            let mut writer = FailAt::new(step);
                            let step_res =
                                Write::write_fmt(&mut writer, format_args!("{rep_trunc}"));
                            prop_assert!(step_res.is_err());
                            prop_assert_eq!(writer.calls, step + 1);
                        }
                    }
                }
            }
        }

        mod errors {
            use proptest::prelude::*;

            use super::super::{ItemErr, ValidationCollector, Vec};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_prefix_matching_push_order(
                    values in crate::boundary::testing::bounded_vec_strategy::<u8>(1, 5),
                ) {
                    let mut collector = ValidationCollector::<ItemErr>::with_limit(8);
                    for &v in &values {
                        collector.push(ItemErr(v));
                    }
                    let report = collector.into_report().unwrap();
                    let expected: Vec<ItemErr> = values.into_iter().map(ItemErr).collect();
                    prop_assert_eq!(report.errors(), expected.as_slice());
                }
            }
        }

        mod into_errors {
            use proptest::prelude::*;

            use super::super::{NonCloneErr, ValidationCollector, Vec};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn consumes_into_identical_error_vector(
                    values in crate::boundary::testing::bounded_vec_strategy::<u8>(1, 10),
                    limit in 1_usize..=8,
                ) {
                    let mut collector = ValidationCollector::<NonCloneErr>::with_limit(limit);
                    for &v in &values {
                        collector.push(NonCloneErr(v));
                    }
                    let report = collector.into_report().unwrap();
                    let expected: Vec<NonCloneErr> =
                        values.iter().take(limit).copied().map(NonCloneErr).collect();
                    prop_assert_eq!(report.is_truncated(), values.len() > limit);
                    prop_assert_eq!(report.into_errors(), expected);
                }
            }
        }

        mod is_truncated {
            use proptest::prelude::*;

            use super::super::{ItemErr, ValidationCollector};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn reflects_whether_push_exceeded_limit(
                    limit in 1_usize..4,
                    extra in 1_usize..4,
                ) {
                    let mut exact = ValidationCollector::<ItemErr>::with_limit(limit);
                    for i in 0..limit {
                        exact.push(ItemErr(u8::try_from(i).unwrap()));
                    }
                    prop_assert!(!exact.into_report().unwrap().is_truncated());

                    let mut overflow = ValidationCollector::<ItemErr>::with_limit(limit);
                    for i in 0..(limit + extra) {
                        overflow.push(ItemErr(u8::try_from(i).unwrap()));
                    }
                    prop_assert!(overflow.into_report().unwrap().is_truncated());
                }
            }
        }
    }
}

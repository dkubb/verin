//! Compile-time carrier dispatch for range domains whose field type spelling
//! does not uniquely identify whether the underlying carrier is an integer,
//! binary float, or `rust_decimal::Decimal`.

use core::num::{
    NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
    NonZeroU16, NonZeroU32, NonZeroU64, NonZeroUsize,
};

#[cfg(feature = "decimal")]
use rust_decimal::Decimal;

use crate::algebra::PredicateSchema;
#[cfg(feature = "decimal")]
use crate::boundary::decimal::{DecimalInRange, DecimalRangeGate};
use crate::boundary::float::{FloatCarrier, FloatCarrierRangeGate, FloatInRange};
#[cfg(feature = "proptest")]
use crate::kernel::DomainType;
use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate};
use crate::primitive::{Numeric, RangeError, Within, WithinGate};

/// Marker selecting integer-carrier range dispatch.
pub struct IntRangeKind;

/// Marker selecting `rust_decimal::Decimal` range dispatch.
#[cfg(feature = "decimal")]
pub struct DecimalRangeKind;

/// Dispatches schema and strategy construction by resolved carrier for closed
/// integer-literal ranges (`MIN..=MAX`).
pub trait IntOrDecimalRangeKind<T, const MIN: i128, const MAX: i128>: Sealed {
    /// Build the JSON Schema for a domain whose raw carrier is `T`.
    #[cfg(feature = "schemars")]
    fn json_schema(schema: &crate::Schema) -> schemars::Schema;

    /// Build a constructive `proptest` strategy for a domain whose raw carrier is `T`.
    #[cfg(feature = "proptest")]
    fn strategy<D>() -> proptest::strategy::BoxedStrategy<D>
    where
        D: DomainType<Raw = T> + core::fmt::Debug + 'static;
}

impl Sealed for IntRangeKind {}

impl<T, const MIN: i128, const MAX: i128> IntOrDecimalRangeKind<T, MIN, MAX> for IntRangeKind
where
    T: Numeric + core::fmt::Debug,
{
    #[cfg(feature = "schemars")]
    #[inline]
    fn json_schema(schema: &crate::Schema) -> schemars::Schema {
        crate::boundary::schemars::schema_to_schemars(schema)
    }

    #[cfg(feature = "proptest")]
    #[inline]
    fn strategy<D>() -> proptest::strategy::BoxedStrategy<D>
    where
        D: DomainType<Raw = T> + core::fmt::Debug + 'static,
    {
        crate::boundary::testing::int_domain_strategy::<D>()
    }
}

#[cfg(feature = "decimal")]
impl Sealed for DecimalRangeKind {}

#[cfg(feature = "decimal")]
impl<const MIN: i128, const MAX: i128> IntOrDecimalRangeKind<Decimal, MIN, MAX>
    for DecimalRangeKind
{
    #[cfg(feature = "schemars")]
    #[inline]
    fn json_schema(_schema: &crate::Schema) -> schemars::Schema {
        crate::boundary::schemars::decimal_domain_schemars()
    }

    #[cfg(feature = "proptest")]
    #[inline]
    fn strategy<D>() -> proptest::strategy::BoxedStrategy<D>
    where
        D: DomainType<Raw = Decimal> + core::fmt::Debug + 'static,
    {
        crate::boundary::testing::decimal_domain_strategy::<D>(
            MIN,
            0,
            MAX,
            0,
            crate::DECIMAL_MAX_SCALE,
        )
    }
}

/// Carrier-based dispatch for closed integer-literal ranges (`MIN..=MAX`) when
/// the field type spelling (`Decimal`) may resolve to either an integer alias
/// (`type Decimal = u8;`) or `rust_decimal::Decimal`.
pub trait IntOrDecimalRange<const MIN: i128, const MAX: i128>: Sized + Sealed {
    /// Resolved range predicate (`Within<MIN, MAX>` or `DecimalInRange<MIN, 0, MAX, 0>`).
    type Predicate: Predicate<Self, Error = RangeError<Self>> + PredicateSchema<Self>;
    /// Compile-time range validity gate.
    type Gate: Gate;
    /// Carrier-specific schema and generator dispatcher.
    type Kind: IntOrDecimalRangeKind<Self, MIN, MAX>;
    /// Maximum distinct cardinality of this range, or `None` when unbounded.
    #[doc(hidden)]
    const MAX_CARDINALITY: Option<u128>;
}

macro_rules! impl_int_or_decimal_range_for_ints {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl<const MIN: i128, const MAX: i128> IntOrDecimalRange<MIN, MAX> for $ty {
                type Predicate = Within<MIN, MAX>;
                type Gate = WithinGate<$ty, MIN, MAX>;
                type Kind = IntRangeKind;
                const MAX_CARDINALITY: Option<u128> =
                    crate::primitive::numeric_range_cardinality::<$ty>(MIN, MAX);
            }
        )+
    };
}

impl_int_or_decimal_range_for_ints!(
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    usize,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroUsize,
);

#[cfg(feature = "decimal")]
impl Sealed for Decimal {}

#[cfg(feature = "decimal")]
impl<const MIN: i128, const MAX: i128> IntOrDecimalRange<MIN, MAX> for Decimal {
    type Predicate = DecimalInRange<MIN, 0, MAX, 0>;
    type Gate = DecimalRangeGate<MIN, 0, MAX, 0>;
    type Kind = DecimalRangeKind;
    const MAX_CARDINALITY: Option<u128> = None;
}

/// Marker selecting binary-float (`f32`/`f64`) range dispatch.
pub struct FloatRangeKind;

#[cfg(feature = "proptest")]
#[doc(hidden)]
pub trait FloatDispatchCarrier:
    FloatCarrier + crate::boundary::testing::FloatSample + core::fmt::Debug
{
}

#[cfg(not(feature = "proptest"))]
#[doc(hidden)]
pub trait FloatDispatchCarrier: FloatCarrier + core::fmt::Debug {}

impl FloatDispatchCarrier for f32 {}
impl FloatDispatchCarrier for f64 {}

/// Dispatches schema and strategy construction by resolved carrier for closed
/// decimal-point ranges (`MIN..=MAX`) on opaque type aliases (`type Real = f64;`
/// or `type Money = Decimal;`).
pub trait FloatOrDecimalRangeKind<
    T,
    const MIN_M: i128,
    const MIN_S: u32,
    const MAX_M: i128,
    const MAX_S: u32,
    const MIN_N: i64,
    const MIN_D: u64,
    const MAX_N: i64,
    const MAX_D: u64,
>: Sealed
{
    /// Build the JSON Schema for a domain whose raw carrier is `T`.
    #[cfg(feature = "schemars")]
    fn json_schema(schema: &crate::Schema) -> schemars::Schema;

    /// Build a constructive `proptest` strategy for a domain whose raw carrier is `T`.
    #[cfg(feature = "proptest")]
    fn strategy<D>() -> proptest::strategy::BoxedStrategy<D>
    where
        D: DomainType<Raw = T> + core::fmt::Debug + 'static;
}

impl Sealed for FloatRangeKind {}

impl<
    T,
    const MIN_M: i128,
    const MIN_S: u32,
    const MAX_M: i128,
    const MAX_S: u32,
    const MIN_N: i64,
    const MIN_D: u64,
    const MAX_N: i64,
    const MAX_D: u64,
> FloatOrDecimalRangeKind<T, MIN_M, MIN_S, MAX_M, MAX_S, MIN_N, MIN_D, MAX_N, MAX_D>
    for FloatRangeKind
where
    T: FloatDispatchCarrier,
{
    #[cfg(feature = "schemars")]
    #[inline]
    fn json_schema(schema: &crate::Schema) -> schemars::Schema {
        crate::boundary::schemars::float_domain_schemars::<T>(schema)
    }

    #[cfg(feature = "proptest")]
    #[inline]
    fn strategy<D>() -> proptest::strategy::BoxedStrategy<D>
    where
        D: DomainType<Raw = T> + core::fmt::Debug + 'static,
    {
        crate::boundary::testing::float_range_strategy::<D>(MIN_N, MIN_D, MAX_N, MAX_D)
    }
}

#[cfg(feature = "decimal")]
impl<
    const MIN_M: i128,
    const MIN_S: u32,
    const MAX_M: i128,
    const MAX_S: u32,
    const MIN_N: i64,
    const MIN_D: u64,
    const MAX_N: i64,
    const MAX_D: u64,
> FloatOrDecimalRangeKind<Decimal, MIN_M, MIN_S, MAX_M, MAX_S, MIN_N, MIN_D, MAX_N, MAX_D>
    for DecimalRangeKind
{
    #[cfg(feature = "schemars")]
    #[inline]
    fn json_schema(_schema: &crate::Schema) -> schemars::Schema {
        crate::boundary::schemars::decimal_domain_schemars()
    }

    #[cfg(feature = "proptest")]
    #[inline]
    fn strategy<D>() -> proptest::strategy::BoxedStrategy<D>
    where
        D: DomainType<Raw = Decimal> + core::fmt::Debug + 'static,
    {
        crate::boundary::testing::decimal_domain_strategy::<D>(
            MIN_M,
            MIN_S,
            MAX_M,
            MAX_S,
            crate::DECIMAL_MAX_SCALE,
        )
    }
}

/// Carrier-based dispatch for closed decimal-point ranges (`MIN..=MAX`) when
/// the field type spelling is an alias that may resolve to `f32`, `f64`, or
/// `rust_decimal::Decimal`.
#[diagnostic::on_unimplemented(
    message = "float or decimal range bounds require an `f32`, `f64`, or `Decimal` carrier, not `{Self}`",
    label = "use integer bounds for integer carriers or a float/`Decimal` carrier for decimal bounds"
)]
pub trait FloatOrDecimalRange<
    const MIN_M: i128,
    const MIN_S: u32,
    const MAX_M: i128,
    const MAX_S: u32,
    const MIN_N: i64,
    const MIN_D: u64,
    const MAX_N: i64,
    const MAX_D: u64,
>: Sized + Sealed
{
    /// Resolved range predicate (`FloatInRange` or `DecimalInRange`).
    type Predicate: Predicate<Self> + PredicateSchema<Self>;
    /// Compile-time range validity gate.
    type Gate: Gate;
    /// Carrier-specific schema and generator dispatcher.
    type Kind: FloatOrDecimalRangeKind<Self, MIN_M, MIN_S, MAX_M, MAX_S, MIN_N, MIN_D, MAX_N, MAX_D>;
}

macro_rules! impl_float_or_decimal_range_for_floats {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl<
                const MIN_M: i128,
                const MIN_S: u32,
                const MAX_M: i128,
                const MAX_S: u32,
                const MIN_N: i64,
                const MIN_D: u64,
                const MAX_N: i64,
                const MAX_D: u64,
            > FloatOrDecimalRange<MIN_M, MIN_S, MAX_M, MAX_S, MIN_N, MIN_D, MAX_N, MAX_D> for $ty
            {
                type Predicate = FloatInRange<MIN_N, MIN_D, MAX_N, MAX_D>;
                type Gate = FloatCarrierRangeGate<$ty, MIN_N, MIN_D, MAX_N, MAX_D>;
                type Kind = FloatRangeKind;
            }
        )+
    };
}

impl_float_or_decimal_range_for_floats!(f32, f64);

#[cfg(feature = "decimal")]
impl<
    const MIN_M: i128,
    const MIN_S: u32,
    const MAX_M: i128,
    const MAX_S: u32,
    const MIN_N: i64,
    const MIN_D: u64,
    const MAX_N: i64,
    const MAX_D: u64,
> FloatOrDecimalRange<MIN_M, MIN_S, MAX_M, MAX_S, MIN_N, MIN_D, MAX_N, MAX_D> for Decimal
{
    type Predicate = DecimalInRange<MIN_M, MIN_S, MAX_M, MAX_S>;
    type Gate = DecimalRangeGate<MIN_M, MIN_S, MAX_M, MAX_S>;
    type Kind = DecimalRangeKind;
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroI8;

    use super::IntOrDecimalRange;

    #[test]
    fn exposes_exact_cardinality_for_ints_and_none_for_decimal() {
        const {
            assert!(matches!(<u8 as IntOrDecimalRange<1, 3>>::MAX_CARDINALITY, Some(3)));
            assert!(matches!(<NonZeroI8 as IntOrDecimalRange<-2, 2>>::MAX_CARDINALITY, Some(4)));
            #[cfg(feature = "decimal")]
            assert!(<rust_decimal::Decimal as IntOrDecimalRange<1, 3>>::MAX_CARDINALITY.is_none());
        }
    }
}

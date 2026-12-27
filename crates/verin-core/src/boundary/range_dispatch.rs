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
}

macro_rules! impl_int_or_decimal_range_for_ints {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl<const MIN: i128, const MAX: i128> IntOrDecimalRange<MIN, MAX> for $ty {
                type Predicate = Within<MIN, MAX>;
                type Gate = WithinGate<$ty, MIN, MAX>;
                type Kind = IntRangeKind;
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
}

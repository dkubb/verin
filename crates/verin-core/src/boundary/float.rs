//! Quarantined IEEE-754 floating-point predicates (`f32` and `f64`).
//!
//! All predicates structurally exclude `NaN` and `±inf` before checking bounds,
//! and encode range bounds as compile-time exact rational pairs `(NUM, DEN)`.

use core::error::Error;
use core::fmt::{self, Debug, Display, Formatter};
use core::marker::PhantomData;
use core::num::NonZeroU64;
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Refined, force_gate};
use crate::primitive::{AtMost, CanonicalFromStr};

const fn f32_next_up(x: f32) -> f32 {
    let bits = x.to_bits();
    if x == 0.0 {
        f32::from_bits(1)
    } else if x > 0.0 {
        f32::from_bits(bits + 1)
    } else {
        f32::from_bits(bits - 1)
    }
}

const fn f32_next_down(x: f32) -> f32 {
    let bits = x.to_bits();
    if x == 0.0 {
        f32::from_bits(0x8000_0001)
    } else if x > 0.0 {
        f32::from_bits(bits - 1)
    } else {
        f32::from_bits(bits + 1)
    }
}

/// Compute the tightest inclusive finite `f32` bounds `(lo, hi)` contained
/// inside `[min, max]` in `f64`.
///
/// Intersects `[min, max]` with `[f32::MIN, f32::MAX]` first so non-finite
/// inputs never produce `±inf` or `NaN`. If `lo > hi`, then no representable
/// finite `f32` value lies in `[min, max]`.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_lossless)]
pub const fn f32_inward_bounds(min: f64, max: f64) -> (f32, f32) {
    const F32_MIN_F64: f64 = f32::MIN as f64;
    const F32_MAX_F64: f64 = f32::MAX as f64;
    if min.is_nan() || max.is_nan() || min > max || max < F32_MIN_F64 || min > F32_MAX_F64 {
        return (1.0, -1.0);
    }
    let min_c = if min < F32_MIN_F64 { F32_MIN_F64 } else { min };
    let max_c = if max > F32_MAX_F64 { F32_MAX_F64 } else { max };
    let mut lo = min_c as f32;
    if (lo as f64) < min_c {
        lo = f32_next_up(lo);
    }
    let mut hi = max_c as f32;
    if (hi as f64) > max_c {
        hi = f32_next_down(hi);
    }
    (lo, hi)
}

/// Convert an exact rational `num / den` to its nearest IEEE-754 `f64`
/// (round-to-nearest-even) without intermediate `i64`/`u64` cast
/// double-rounding.
///
/// For every non-zero `num: i64` and `den: NonZeroU64`, `2^-64 < |num| / den <= 2^63`,
/// so the exact result is always a normal finite IEEE-754 `f64` and `mag << (52 - exp) < 2^117`
/// fits in `u128` without overflow.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, clippy::cast_sign_loss)]
pub const fn rational_to_f64_exact(num: i64, den: NonZeroU64) -> f64 {
    if num == 0 {
        return 0.0;
    }
    let sign_bit: u64 = if num < 0 { 1_u64 << 63 } else { 0 };
    let mag = num.unsigned_abs() as u128;
    let den_u128 = den.get() as u128;
    let mb = 127 - (mag.leading_zeros() as i32);
    let db = 127 - (den_u128.leading_zeros() as i32);
    let mut exp = mb - db;
    let under = if exp >= 0 {
        mag < (den_u128 << (exp as u32))
    } else {
        (mag << ((-exp) as u32)) < den_u128
    };
    if under {
        exp -= 1;
    }
    let shift = 52 - exp;
    let (num_scaled, den_scaled) = if shift >= 0 {
        (mag << (shift as u32), den_u128)
    } else {
        (mag, den_u128 << ((-shift) as u32))
    };
    let mut q = (num_scaled / den_scaled) as u64;
    let rem = num_scaled % den_scaled;
    let twice_rem = rem << 1;
    if twice_rem > den_scaled || (twice_rem == den_scaled && (q & 1) == 1) {
        q += 1;
        if q == (1_u64 << 53) {
            q >>= 1;
            exp += 1;
        }
    }
    let exp_bits = ((exp + 1023) as u64) << 52;
    let frac_bits = q & ((1_u64 << 52) - 1);
    f64::from_bits(sign_bit | exp_bits | frac_bits)
}

/// Failure reason when reducing a base-10 decimal bound `(mantissa, scale)`
/// into a compile-time rational `(i64, u64)` for [`FloatInRange`].
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecimalRationalError {
    /// Reduced numerator exceeded `i64` range.
    NumeratorOverflow,
    /// Reduced denominator exceeded `u64` range.
    DenominatorOverflow,
}

/// Reduce a base-10 decimal bound `(mantissa, scale)` (`scale <= 28`) by
/// stripping shared factors of 10 into an exact `(i64, u64)` rational pair.
///
/// If the power-of-10 reduction already fits in `(i64, u64)`, it is returned
/// unchanged so existing rational type identities are preserved. Otherwise,
/// remaining common prime factors of `2` and `5` are cancelled so exact
/// dyadic fractions such as `2^-20` or `1 + 2^-20` fit within `(i64, u64)`.
///
/// # Errors
///
/// Returns [`DecimalRationalError::NumeratorOverflow`] when the reduced
/// numerator exceeds `i64`, or [`DecimalRationalError::DenominatorOverflow`]
/// when the reduced denominator exceeds `u64`.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub fn reduce_decimal_to_rational(
    mantissa: i128,
    scale: Refined<u32, AtMost<28>>,
) -> Result<(i64, u64), DecimalRationalError> {
    let mut num = mantissa;
    let mut den: u128 = 10_u128.pow(*scale.as_inner());
    while den > 1 && num % 10 == 0 {
        num /= 10;
        den /= 10;
    }
    if let (Ok(num_i64), Ok(den_u64)) = (i64::try_from(num), u64::try_from(den)) {
        return Ok((num_i64, den_u64));
    }
    while den.is_multiple_of(2) && num % 2 == 0 {
        num /= 2;
        den /= 2;
    }
    while den.is_multiple_of(5) && num % 5 == 0 {
        num /= 5;
        den /= 5;
    }
    let num_i64 = i64::try_from(num).map_err(|_| DecimalRationalError::NumeratorOverflow)?;
    let den_u64 = u64::try_from(den).map_err(|_| DecimalRationalError::DenominatorOverflow)?;
    Ok((num_i64, den_u64))
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Failure reason when reducing a base-10 decimal bound `(mantissa, scale)`
    /// into a compile-time rational `(i64, u64)` for [`FloatInRange`].
    #[allow(missing_docs)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum DecimalRationalError {
        /// Reduced numerator exceeded `i64` range.
        NumeratorOverflow,
        /// Reduced denominator exceeded `u64` range.
        DenominatorOverflow,
    }

    /// Exact power of ten `10^k` in mathematical integers.
    pub open spec fn spec_pow10_int(k: nat) -> int
        decreases k,
    {
        if k == 0 {
            1
        } else {
            10 * spec_pow10_int((k - 1) as nat)
        }
    }

    proof fn lemma_pow10_bound(k: nat)
        requires
            k <= 28,
        ensures
            spec_pow10_int(k) >= 1,
            spec_pow10_int(k) <= 10_000_000_000_000_000_000_000_000_000int,
    {
        lemma_pow10_le_step(k);
    }

    proof fn lemma_pow10_le_step(k: nat)
        requires
            k <= 28,
        ensures
            spec_pow10_int(k) >= 1,
            k == 0 ==> spec_pow10_int(k) == 1,
            k <= 27 ==> spec_pow10_int(k) * 10 <= 10_000_000_000_000_000_000_000_000_000int,
            k <= 28 ==> spec_pow10_int(k) <= 10_000_000_000_000_000_000_000_000_000int,
        decreases k,
    {
        if k > 0 {
            lemma_pow10_le_step((k - 1) as nat);
            if k == 28 {
                assert(spec_pow10_int(27) * 10 <= 10_000_000_000_000_000_000_000_000_000int);
            } else {
                lemma_pow10_monotone(k, 27);
                lemma_pow10_27();
            }
        }
    }

    proof fn lemma_pow10_monotone(a: nat, b: nat)
        requires
            a <= b,
        ensures
            spec_pow10_int(a) >= 1,
            spec_pow10_int(a) <= spec_pow10_int(b),
        decreases b,
    {
        if a < b {
            lemma_pow10_monotone(a, (b - 1) as nat);
        } else if a > 0 {
            lemma_pow10_monotone((a - 1) as nat, (a - 1) as nat);
        }
    }

    proof fn lemma_pow10_27()
        ensures
            spec_pow10_int(27) == 1_000_000_000_000_000_000_000_000_000int,
    {
        assert(spec_pow10_int(0) == 1);
        assert(spec_pow10_int(1) == 10);
        assert(spec_pow10_int(2) == 100);
        assert(spec_pow10_int(3) == 1_000);
        assert(spec_pow10_int(4) == 10_000);
        assert(spec_pow10_int(5) == 100_000);
        assert(spec_pow10_int(6) == 1_000_000);
        assert(spec_pow10_int(7) == 10_000_000);
        assert(spec_pow10_int(8) == 100_000_000);
        assert(spec_pow10_int(9) == 1_000_000_000);
        assert(spec_pow10_int(10) == 10_000_000_000);
        assert(spec_pow10_int(11) == 100_000_000_000);
        assert(spec_pow10_int(12) == 1_000_000_000_000);
        assert(spec_pow10_int(13) == 10_000_000_000_000);
        assert(spec_pow10_int(14) == 100_000_000_000_000);
        assert(spec_pow10_int(15) == 1_000_000_000_000_000);
        assert(spec_pow10_int(16) == 10_000_000_000_000_000);
        assert(spec_pow10_int(17) == 100_000_000_000_000_000);
        assert(spec_pow10_int(18) == 1_000_000_000_000_000_000);
        assert(spec_pow10_int(19) == 10_000_000_000_000_000_000);
        assert(spec_pow10_int(20) == 100_000_000_000_000_000_000);
        assert(spec_pow10_int(21) == 1_000_000_000_000_000_000_000);
        assert(spec_pow10_int(22) == 10_000_000_000_000_000_000_000);
        assert(spec_pow10_int(23) == 100_000_000_000_000_000_000_000);
        assert(spec_pow10_int(24) == 1_000_000_000_000_000_000_000_000);
        assert(spec_pow10_int(25) == 10_000_000_000_000_000_000_000_000);
        assert(spec_pow10_int(26) == 100_000_000_000_000_000_000_000_000);
        assert(spec_pow10_int(27) == 1_000_000_000_000_000_000_000_000_000);
    }

    fn verus_pow10_u128(k: u32) -> (out: u128)
        requires
            k <= 28,
        ensures
            out as int == spec_pow10_int(k as nat),
            out >= 1,
    {
        let mut acc: u128 = 1;
        let mut i: u32 = 0;
        while i < k
            invariant
                0 <= i <= k <= 28,
                acc as int == spec_pow10_int(i as nat),
            decreases k - i,
        {
            proof {
                lemma_pow10_le_step(i as nat);
            }
            acc = acc * 10;
            i += 1;
        }
        proof {
            lemma_pow10_bound(k as nat);
        }
        acc
    }

    /// Deterministic specification of base-10 reduction of `(mantissa, scale)`
    /// stripping shared factors of 10.
    pub open spec fn spec_reduce_decimal(mantissa: int, scale: nat) -> (int, int)
        decreases scale,
    {
        if scale > 0 && mantissa % 10 == 0 {
            spec_reduce_decimal(mantissa / 10, (scale - 1) as nat)
        } else {
            (mantissa, spec_pow10_int(scale))
        }
    }

    proof fn lemma_reduce_decimal_invariants(mantissa: int, scale: nat)
        ensures
            spec_reduce_decimal(mantissa, scale).1 >= 1,
            spec_reduce_decimal(mantissa, scale).0 * spec_pow10_int(scale)
                == mantissa * spec_reduce_decimal(mantissa, scale).1,
            spec_reduce_decimal(mantissa, scale).1 == 1
                || spec_reduce_decimal(mantissa, scale).0 % 10 != 0,
        decreases scale,
    {
        if scale > 0 && mantissa % 10 == 0 {
            lemma_reduce_decimal_invariants(mantissa / 10, (scale - 1) as nat);
            let (r_num, r_den) = spec_reduce_decimal(mantissa / 10, (scale - 1) as nat);
            assert(r_num * spec_pow10_int((scale - 1) as nat) == (mantissa / 10) * r_den);
            assert(spec_pow10_int(scale) == 10 * spec_pow10_int((scale - 1) as nat));
            assert((mantissa / 10) * 10 == mantissa);
            assert(r_num * spec_pow10_int(scale) == mantissa * r_den) by (nonlinear_arith)
                requires
                    r_num * spec_pow10_int((scale - 1) as nat) == (mantissa / 10) * r_den,
                    spec_pow10_int(scale) == 10 * spec_pow10_int((scale - 1) as nat),
                    (mantissa / 10) * 10 == mantissa,
            ;
        } else {
            lemma_pow10_monotone(0, scale);
        }
    }

    /// Repeatedly cancel a prime factor (`2` or `5`) shared by `num` and `den`.
    pub open spec fn spec_cancel_factor(num: int, den: int, factor: int) -> (int, int)
        decreases if den > 0 { den as nat } else { 0nat },
    {
        if (factor == 2 || factor == 5) && den >= factor && den % factor == 0 && num % factor == 0 {
            spec_cancel_factor(num / factor, den / factor, factor)
        } else {
            (num, den)
        }
    }

    /// Full decimal-to-rational reduction: strip powers of 10 first (preserving
    /// existing `(i64, u64)` pairs), and on overflow cancel remaining common
    /// factors of `2` and `5`.
    pub open spec fn spec_reduce_decimal_full(mantissa: int, scale: nat) -> (int, int) {
        let (n10, d10) = spec_reduce_decimal(mantissa, scale);
        if (i64::MIN as int) <= n10 && n10 <= (i64::MAX as int) && d10 <= (u64::MAX as int) {
            (n10, d10)
        } else {
            let (n2, d2) = spec_cancel_factor(n10, d10, 2);
            spec_cancel_factor(n2, d2, 5)
        }
    }

    proof fn lemma_cancel_factor_preserves(num: int, den: int, factor: int)
        requires
            den >= 1,
            factor >= 2,
        ensures
            spec_cancel_factor(num, den, factor).1 >= 1,
            spec_cancel_factor(num, den, factor).0 * den
                == num * spec_cancel_factor(num, den, factor).1,
        decreases den as nat,
    {
        if den >= factor && den % factor == 0 && num % factor == 0 {
            let qn = num / factor;
            let qd = den / factor;
            assert(qd >= 1 && qd < den && qd * factor == den && qn * factor == num)
                by (nonlinear_arith)
                requires
                    den >= factor,
                    factor >= 2,
                    den % factor == 0,
                    num % factor == 0,
                    qn == num / factor,
                    qd == den / factor,
            ;
            lemma_cancel_factor_preserves(qn, qd, factor);
            let (rn, rd) = spec_cancel_factor(qn, qd, factor);
            assert(rn * den == num * rd) by (nonlinear_arith)
                requires
                    rn * qd == qn * rd,
                    qd * factor == den,
                    qn * factor == num,
            ;
        }
    }

    /// Verus-verified base-10 decimal-to-rational reducer proving exact value
    /// preservation (`num * 10^scale == mantissa * den`), denominator positivity,
    /// and exact overflow errors.
    pub fn reduce_decimal_to_rational(
        mantissa: i128,
        scale: Refined<u32, AtMost<28>>,
    ) -> (out: Result<(i64, u64), DecimalRationalError>)
        requires
            scale.spec_inner() <= 28,
        ensures
            out matches Ok((num, den)) ==> (
                (num as int, den as int) == spec_reduce_decimal_full(mantissa as int, scale.spec_inner() as nat)
                && den >= 1
                && (num as int) * spec_pow10_int(scale.spec_inner() as nat)
                    == (mantissa as int) * (den as int)
            ),
            out matches Err(DecimalRationalError::NumeratorOverflow) ==> (
                spec_reduce_decimal_full(mantissa as int, scale.spec_inner() as nat).0 < (i64::MIN as int)
                || spec_reduce_decimal_full(mantissa as int, scale.spec_inner() as nat).0 > (i64::MAX as int)
            ),
            out matches Err(DecimalRationalError::DenominatorOverflow) ==> (
                (i64::MIN as int) <= spec_reduce_decimal_full(mantissa as int, scale.spec_inner() as nat).0
                && spec_reduce_decimal_full(mantissa as int, scale.spec_inner() as nat).0 <= (i64::MAX as int)
                && spec_reduce_decimal_full(mantissa as int, scale.spec_inner() as nat).1 > (u64::MAX as int)
            ),
    {
        let s = *scale.as_inner();
        let mut num = mantissa;
        let mut rem_scale: u32 = s;
        let mut den: u128 = verus_pow10_u128(s);
        while rem_scale > 0 && num % 10 == 0
            invariant
                0 <= rem_scale <= s <= 28,
                den as int == spec_pow10_int(rem_scale as nat),
                den >= 1,
                spec_reduce_decimal(num as int, rem_scale as nat)
                    == spec_reduce_decimal(mantissa as int, s as nat),
            decreases rem_scale,
        {
            proof {
                let old_num = num as int;
                let old_den = den as int;
                let prev_pow = spec_pow10_int((rem_scale - 1) as nat);
                assert(old_den == 10 * prev_pow);
                lemma_pow10_bound((rem_scale - 1) as nat);
                assert(prev_pow >= 1);
                assert((num / 10) as int * 10 == old_num && old_num % 10 == 0 && (num / 10) as int == old_num / 10)
                    by (nonlinear_arith)
                    requires
                        num % 10 == 0,
                        old_num == num as int,
                ;
                assert((den / 10) as int == prev_pow) by (nonlinear_arith)
                    requires
                        old_den == 10 * prev_pow,
                        old_den == den as int,
                        prev_pow >= 1,
                ;
            }
            num = num / 10;
            den = den / 10;
            rem_scale = rem_scale - 1;
        }
        proof {
            if rem_scale > 0 {
                assert(num % 10 != 0);
                assert((num as int) % 10 != 0) by (nonlinear_arith)
                    requires
                        num % 10 != 0,
                ;
            }
            assert(spec_reduce_decimal(num as int, rem_scale as nat) == (num as int, den as int));
            lemma_reduce_decimal_invariants(mantissa as int, s as nat);
        }
        if num >= (i64::MIN as i128) && num <= (i64::MAX as i128) && den <= (u64::MAX as u128) {
            return Ok((num as i64, den as u64));
        }
        let ghost n10 = num as int;
        let ghost d10 = den as int;
        while den % 2 == 0 && num % 2 == 0
            invariant
                den >= 1,
                spec_cancel_factor(num as int, den as int, 2) == spec_cancel_factor(n10, d10, 2),
            decreases den,
        {
            proof {
                assert(den >= 2 && (den as int) % 2 == 0 && (num as int) % 2 == 0
                    && (den / 2) as int == (den as int) / 2
                    && (num / 2) as int == (num as int) / 2
                    && (den / 2) >= 1 && (den / 2) < den)
                    by (nonlinear_arith)
                    requires
                        den >= 1,
                        den % 2 == 0,
                        num % 2 == 0,
                ;
            }
            num = num / 2;
            den = den / 2;
        }
        proof {
            assert(spec_cancel_factor(num as int, den as int, 2) == (num as int, den as int)) by {
                if den >= 2 && (den as int) % 2 == 0 && (num as int) % 2 == 0 {
                    assert(den % 2 == 0 && num % 2 == 0) by (nonlinear_arith)
                        requires
                            (den as int) % 2 == 0,
                            (num as int) % 2 == 0,
                    ;
                    assert(false);
                }
            };
            lemma_cancel_factor_preserves(n10, d10, 2);
        }
        let ghost n2 = num as int;
        let ghost d2 = den as int;
        while den % 5 == 0 && num % 5 == 0
            invariant
                den >= 1,
                spec_cancel_factor(num as int, den as int, 5) == spec_cancel_factor(n2, d2, 5),
            decreases den,
        {
            proof {
                assert(den >= 5 && (den as int) % 5 == 0 && (num as int) % 5 == 0
                    && (den / 5) as int == (den as int) / 5
                    && (num / 5) as int == (num as int) / 5
                    && (den / 5) >= 1 && (den / 5) < den)
                    by (nonlinear_arith)
                    requires
                        den >= 1,
                        den % 5 == 0,
                        num % 5 == 0,
                ;
            }
            num = num / 5;
            den = den / 5;
        }
        proof {
            assert(spec_cancel_factor(num as int, den as int, 5) == (num as int, den as int)) by {
                if den >= 5 && (den as int) % 5 == 0 && (num as int) % 5 == 0 {
                    assert(den % 5 == 0 && num % 5 == 0) by (nonlinear_arith)
                        requires
                            (den as int) % 5 == 0,
                            (num as int) % 5 == 0,
                    ;
                    assert(false);
                }
            };
            lemma_cancel_factor_preserves(n2, d2, 5);
            assert((num as int) * spec_pow10_int(s as nat) == (mantissa as int) * (den as int))
                by (nonlinear_arith)
                requires
                    n10 * spec_pow10_int(s as nat) == (mantissa as int) * d10,
                    n2 * d10 == n10 * d2,
                    (num as int) * d2 == n2 * (den as int),
                    d10 >= 1,
                    d2 >= 1,
            ;
        }
        if num < (i64::MIN as i128) || num > (i64::MAX as i128) {
            return Err(DecimalRationalError::NumeratorOverflow);
        }
        let num_i64 = num as i64;
        if den > (u64::MAX as u128) {
            return Err(DecimalRationalError::DenominatorOverflow);
        }
        let den_u64 = den as u64;
        Ok((num_i64, den_u64))
    }
}

/// Sealed compile-time guard asserting that a float domain's resolved carrier
/// matches the primitive float suffix written on a bound literal.
#[diagnostic::on_unimplemented(
    message = "float bound suffix `{S}` does not match carrier `{Self}`",
    label = "use unsuffixed literals or match the carrier's float type"
)]
pub trait FloatSuffixCarrier<S>: Sealed {}

impl FloatSuffixCarrier<f32> for f32 {}
impl FloatSuffixCarrier<f64> for f64 {}

/// Compile-time assertion that `T` matches float literal suffix `S`.
#[doc(hidden)]
#[inline]
pub const fn assert_float_suffix_carrier<T: FloatSuffixCarrier<S>, S>() {}

/// Returns `true` iff `s` is a canonical finite non-negative-zero float
/// spelling: either a canonical integer (`"0"`, `"1"`, `"-42"`), or an
/// optional `'-'`, a canonical non-negative integer part (`"0"` or
/// `[1-9][0-9]*`), `'.'`, and one or more ASCII digits ending in `'1'..='9'`
/// (rejecting leading `'+'`, leading zeros, `.2`, `1.`, exponents, trailing
/// fractional zeros like `"0.20"`/`"0.0"`/`"1.0"`, and `"-0"`/`"-0.0"`).
#[must_use]
pub fn is_canonical_float_str(s: &str) -> bool {
    let Some((int_part, frac_part)) = s.split_once('.') else {
        return crate::primitive::is_canonical_int_str(s);
    };
    let int_digits = int_part.strip_prefix('-').unwrap_or(int_part);
    let frac_bytes = frac_part.as_bytes();
    crate::primitive::numeric::is_canonical_unsigned_int_str(int_digits)
        && frac_bytes.last().is_some_and(|b| matches!(b, b'1'..=b'9'))
        && frac_bytes.iter().all(u8::is_ascii_digit)
}

impl CanonicalFromStr for f32 {
    #[inline]
    fn canonical_from_str(s: &str) -> Result<Self, Self::Err> {
        if is_canonical_float_str(s) {
            <Self as core::str::FromStr>::from_str(s)
        } else {
            <Self as core::str::FromStr>::from_str("!")
        }
    }
}

impl CanonicalFromStr for f64 {
    #[inline]
    fn canonical_from_str(s: &str) -> Result<Self, Self::Err> {
        if is_canonical_float_str(s) {
            <Self as core::str::FromStr>::from_str(s)
        } else {
            <Self as core::str::FromStr>::from_str("!")
        }
    }
}

/// Sealed helper trait exposing finite checks and `f64` widening for `f32`/`f64`.
pub trait FloatCarrier: Sealed + Copy + Debug + Display {
    /// Whether `Self` is `f32` (used by compile-time range inhabitedness gates).
    const IS_F32: bool;

    /// Minimum finite value of `Self` widened losslessly into `f64`.
    const FINITE_MIN_F64: f64;

    /// Maximum finite value of `Self` widened losslessly into `f64`.
    const FINITE_MAX_F64: f64;

    /// Returns `true` if `self` is `NaN`.
    fn is_nan(self) -> bool;

    /// Returns `true` if `self` is positive or negative infinity.
    fn is_infinite(self) -> bool;

    /// Returns `true` if `self` is IEEE-754 negative zero (`-0.0`).
    fn is_neg_zero(self) -> bool;

    /// Convert to `f64` without precision loss.
    fn to_f64(self) -> f64;

    /// Clamp inclusive `f64` bounds `[min, max]` inward to exact representable
    /// `Self` endpoints widened into `f64`.
    fn clamp_range_inward(min: f64, max: f64) -> (f64, f64);
}

impl Sealed for f32 {}
impl FloatCarrier for f32 {
    const IS_F32: bool = true;

    #[allow(clippy::cast_lossless)]
    const FINITE_MIN_F64: f64 = f32::MIN as f64;

    #[allow(clippy::cast_lossless)]
    const FINITE_MAX_F64: f64 = f32::MAX as f64;

    #[inline]
    fn is_nan(self) -> bool {
        f32::is_nan(self)
    }

    #[inline]
    fn is_infinite(self) -> bool {
        f32::is_infinite(self)
    }

    #[inline]
    fn is_neg_zero(self) -> bool {
        self.to_bits() == (-0.0_f32).to_bits()
    }

    #[inline]
    fn to_f64(self) -> f64 {
        f64::from(self)
    }

    #[inline]
    fn clamp_range_inward(min: f64, max: f64) -> (f64, f64) {
        let (lo, hi) = f32_inward_bounds(min, max);
        (f64::from(lo), f64::from(hi))
    }
}

impl Sealed for f64 {}
impl FloatCarrier for f64 {
    const IS_F32: bool = false;

    const FINITE_MIN_F64: f64 = f64::MIN;

    const FINITE_MAX_F64: f64 = f64::MAX;

    #[inline]
    fn is_nan(self) -> bool {
        f64::is_nan(self)
    }

    #[inline]
    fn is_infinite(self) -> bool {
        f64::is_infinite(self)
    }

    #[inline]
    fn is_neg_zero(self) -> bool {
        self.to_bits() == (-0.0_f64).to_bits()
    }

    #[inline]
    fn to_f64(self) -> f64 {
        self
    }

    #[inline]
    fn clamp_range_inward(min: f64, max: f64) -> (f64, f64) {
        (min, max)
    }
}

/// Error returned by [`Finite`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FiniteError {
    /// Value was IEEE-754 `NaN`.
    IsNan,
    /// Value was positive or negative infinity.
    IsInfinite,
    /// Value was IEEE-754 negative zero (`-0.0`).
    IsNegZero,
}

impl Display for FiniteError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsNan => f.write_str("floating-point value must not be NaN"),
            Self::IsInfinite => f.write_str("floating-point value must be finite"),
            Self::IsNegZero => f.write_str("floating-point value must not be negative zero"),
        }
    }
}

impl Error for FiniteError {}

/// Predicate requiring a finite floating-point value (neither `NaN`, `±inf`, nor `-0.0`).
pub struct Finite;

impl<T: FloatCarrier> Predicate<T> for Finite {
    type Error = FiniteError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        if value.is_nan() {
            return Err(FiniteError::IsNan);
        }
        if value.is_infinite() {
            return Err(FiniteError::IsInfinite);
        }
        if value.is_neg_zero() {
            return Err(FiniteError::IsNegZero);
        }
        Ok(())
    }
}

/// Error returned by [`FloatInRange`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FloatRangeError<T> {
    /// Value was IEEE-754 `NaN`.
    IsNan,
    /// Value was positive or negative infinity.
    IsInfinite,
    /// Value was IEEE-754 negative zero (`-0.0`).
    IsNegZero,
    /// Finite value fell below the allowed inclusive minimum.
    BelowMin {
        /// Rejected value.
        value: T,
        /// Declared inclusive minimum rounded to nearest-even `f64`.
        bound: f64,
        /// Smallest representable `f32` accepted when `bound` rounds inward.
        effective_f32: Option<f32>,
    },
    /// Finite value exceeded the allowed inclusive maximum.
    AboveMax {
        /// Rejected value.
        value: T,
        /// Declared inclusive maximum rounded to nearest-even `f64`.
        bound: f64,
        /// Largest representable `f32` accepted when `bound` rounds inward.
        effective_f32: Option<f32>,
    },
}

impl<T: Display> Display for FloatRangeError<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsNan => f.write_str("floating-point value must not be NaN"),
            Self::IsInfinite => f.write_str("floating-point value must be finite"),
            Self::IsNegZero => f.write_str("floating-point value must not be negative zero"),
            Self::BelowMin { value, bound, effective_f32: Some(effective) } => write!(
                f,
                "value {value} is below the allowed minimum {bound} \
                 (smallest representable f32: {effective})"
            ),
            Self::BelowMin { value, bound, effective_f32: None } => {
                write!(f, "value {value} is below the allowed minimum {bound}")
            }
            Self::AboveMax { value, bound, effective_f32: Some(effective) } => write!(
                f,
                "value {value} exceeds the allowed maximum {bound} \
                 (largest representable f32: {effective})"
            ),
            Self::AboveMax { value, bound, effective_f32: None } => {
                write!(f, "value {value} exceeds the allowed maximum {bound}")
            }
        }
    }
}

impl<T: Debug + Display> Error for FloatRangeError<T> {}

/// Compile-time gate enforcing non-zero denominators and `MIN <= MAX` for
/// [`FloatInRange`].
pub struct FloatRangeGate<
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
>;

impl<const MIN_NUM: i64, const MIN_DEN: u64, const MAX_NUM: i64, const MAX_DEN: u64> Sealed
    for FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
}

impl<const MIN_NUM: i64, const MIN_DEN: u64, const MAX_NUM: i64, const MAX_DEN: u64> Gate
    for FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    const VALID: () = {
        assert!(MIN_DEN > 0 && MAX_DEN > 0, "float rational denominator must be > 0");
        assert!(
            (MIN_NUM as i128) * (MAX_DEN as i128) <= (MAX_NUM as i128) * (MIN_DEN as i128),
            "float range requires MIN <= MAX"
        );
    };
}

impl<const MIN_NUM: i64, const MIN_DEN: u64, const MAX_NUM: i64, const MAX_DEN: u64>
    FloatRangeGate<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    /// Declared inclusive minimum rounded to nearest `f64`.
    #[doc(hidden)]
    pub const MIN_F64: f64 = {
        let () = Self::VALID;
        let Some(den) = NonZeroU64::new(MIN_DEN) else {
            panic!("float rational denominator must be > 0");
        };
        rational_to_f64_exact(MIN_NUM, den)
    };

    /// Declared inclusive maximum rounded to nearest `f64`.
    #[doc(hidden)]
    pub const MAX_F64: f64 = {
        let () = Self::VALID;
        let Some(den) = NonZeroU64::new(MAX_DEN) else {
            panic!("float rational denominator must be > 0");
        };
        rational_to_f64_exact(MAX_NUM, den)
    };
}

/// Compile-time carrier-aware gate enforcing [`FloatRangeGate`] and, for `f32`,
/// that at least one representable `f32` value falls inside the interval.
pub struct FloatCarrierRangeGate<
    T: FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
>(PhantomData<fn() -> T>);

impl<
    T: FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> Sealed for FloatCarrierRangeGate<T, MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
}

impl<
    T: FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> Gate for FloatCarrierRangeGate<T, MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    const VALID: () = {
        let () = FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::VALID;
        if T::IS_F32 {
            let (lo, hi) = f32_inward_bounds(
                FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MIN_F64,
                FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MAX_F64,
            );
            assert!(lo <= hi, "float range contains no representable f32 values");
        }
    };
}

impl<
    T: FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> FloatCarrierRangeGate<T, MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    /// Smallest representable `f32` inside the interval when `T` is `f32` and
    /// `MIN_F64` is not itself an exact `f32` value.
    #[doc(hidden)]
    pub const EFFECTIVE_MIN_F32: Option<f32> = {
        let () = Self::VALID;
        if T::IS_F32 {
            let min = FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MIN_F64;
            let max = FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MAX_F64;
            let (lo, _) = f32_inward_bounds(min, max);
            if (lo as f64) > min { Some(lo) } else { None }
        } else {
            None
        }
    };

    /// Largest representable `f32` inside the interval when `T` is `f32` and
    /// `MAX_F64` is not itself an exact `f32` value.
    #[doc(hidden)]
    pub const EFFECTIVE_MAX_F32: Option<f32> = {
        let () = Self::VALID;
        if T::IS_F32 {
            let min = FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MIN_F64;
            let max = FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MAX_F64;
            let (_, hi) = f32_inward_bounds(min, max);
            if (hi as f64) < max { Some(hi) } else { None }
        } else {
            None
        }
    };
}

/// Predicate requiring a finite float in `[MIN_NUM / MIN_DEN, MAX_NUM / MAX_DEN]`.
///
/// Both endpoints can round to the same nearest `f32` outside the interval.
///
/// ```compile_fail,E0080
/// use verin_core::{FloatCarrierRangeGate, Gate};
/// const _: () = FloatCarrierRangeGate::<f32, 100_000_001, 100_000_000, 100_000_002, 100_000_000>::VALID;
/// ```
///
/// ```compile_fail,E0080
/// use verin_core::{FloatCarrierRangeGate, Gate};
/// const _: () = FloatCarrierRangeGate::<f32, 1, 10, 1, 10>::VALID;
/// ```
pub struct FloatInRange<
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
>;

impl<
    T: FloatCarrier,
    const MIN_NUM: i64,
    const MIN_DEN: u64,
    const MAX_NUM: i64,
    const MAX_DEN: u64,
> Predicate<T> for FloatInRange<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>
{
    type Error = FloatRangeError<T>;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &T) -> Result<(), Self::Error> {
        force_gate::<FloatCarrierRangeGate<T, MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>>();
        if value.is_nan() {
            return Err(FloatRangeError::IsNan);
        }
        if value.is_infinite() {
            return Err(FloatRangeError::IsInfinite);
        }
        if value.is_neg_zero() {
            return Err(FloatRangeError::IsNegZero);
        }
        let v = value.to_f64();
        let min = FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MIN_F64;
        let max = FloatRangeGate::<MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::MAX_F64;
        if v < min {
            return Err(FloatRangeError::BelowMin {
                value: *value,
                bound: min,
                effective_f32: FloatCarrierRangeGate::<T, MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::EFFECTIVE_MIN_F32,
            });
        }
        if v > max {
            return Err(FloatRangeError::AboveMax {
                value: *value,
                bound: max,
                effective_f32: FloatCarrierRangeGate::<T, MIN_NUM, MIN_DEN, MAX_NUM, MAX_DEN>::EFFECTIVE_MAX_F32,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod canonical_from_str {
        use crate::boundary::float::is_canonical_float_str;
        use crate::primitive::CanonicalFromStr;

        #[test]
        fn accepts_canonical_floats_and_rejects_non_canonical_spellings() {
            for good in ["0", "1", "-1", "0.2", "-0.2", "1.5", "10.05", "42"] {
                assert!(is_canonical_float_str(good), "expected {good:?} valid");
                assert!(f32::canonical_from_str(good).is_ok());
                assert!(f64::canonical_from_str(good).is_ok());
            }
            for bad in [
                "", "-", "+0.2", ".2", "1.", "+.2", "00.2", "01.5", "2e-1", "2E-1", "1e0", "0.20",
                "0.0", "1.0", "-0", "-0.0", "0.2.3", " 0.2", "0.2 ", "NaN", "inf",
            ] {
                assert!(!is_canonical_float_str(bad), "expected {bad:?} invalid");
                assert!(f32::canonical_from_str(bad).is_err());
                assert!(f64::canonical_from_str(bad).is_err());
            }
        }
    }

    mod clamp_range_inward {
        use crate::{FloatCarrier, FloatCarrierRangeGate, force_gate};

        #[test]
        fn excludes_nearest_value_outside_a_singleton() {
            force_gate::<FloatCarrierRangeGate<f64, 1, 10, 1, 10>>();
            force_gate::<
                FloatCarrierRangeGate<f64, 100_000_001, 100_000_000, 100_000_002, 100_000_000>,
            >();
            force_gate::<FloatCarrierRangeGate<f32, 1, 2, 1, 2>>();
            let above = 0.1_f32;
            assert_eq!(
                f32::clamp_range_inward(0.1, 0.1),
                (f64::from(above), f64::from(above.next_down()))
            );
            assert_eq!(f64::clamp_range_inward(0.1, 0.1), (0.1, 0.1));
        }
    }

    mod reduce_decimal_to_rational {
        use crate::boundary::float::{DecimalRationalError, reduce_decimal_to_rational};
        use crate::kernel::Refined;
        use crate::primitive::AtMost;

        #[test]
        fn numerator_error_precedes_denominator_error() {
            let large = (1_i128 << 63) + 1;
            for n in [-large, large] {
                assert_eq!(
                    reduce_decimal_to_rational(n, scale(20)),
                    Err(DecimalRationalError::NumeratorOverflow)
                );
            }
        }

        fn scale(n: u32) -> Refined<u32, AtMost<28>> {
            Refined::<u32, AtMost<28>>::const_try_new(n).unwrap()
        }

        #[test]
        fn reduces_decimals_and_reports_numerator_and_denominator_overflow() {
            assert_eq!(reduce_decimal_to_rational(-(1_i128 << 64), scale(1)), Ok((i64::MIN, 5)));
            assert_eq!(
                reduce_decimal_to_rational(1_i128 << 64, scale(1)),
                Err(DecimalRationalError::NumeratorOverflow)
            );
            assert_eq!(reduce_decimal_to_rational(0, scale(2)), Ok((0, 1)));
            assert_eq!(reduce_decimal_to_rational(150, scale(2)), Ok((15, 10)));
            assert_eq!(reduce_decimal_to_rational(-250, scale(2)), Ok((-25, 10)));
            assert_eq!(reduce_decimal_to_rational(25, scale(2)), Ok((25, 100)));
            assert_eq!(reduce_decimal_to_rational(-20, scale(0)), Ok((-20, 1)));
            // Dyadic fractions 2^-20 and 1 + 2^-20 require cancelling shared factors of 5.
            assert_eq!(
                reduce_decimal_to_rational(95_367_431_640_625, scale(20)),
                Ok((1, 1_048_576))
            );
            assert_eq!(
                reduce_decimal_to_rational(100_000_095_367_431_640_625, scale(20)),
                Ok((1_048_577, 1_048_576))
            );
            // Powers of 2 cancelling on overflow (2^20 / 10^20 = 1 / 5^20).
            assert_eq!(
                reduce_decimal_to_rational(1_048_576, scale(20)),
                Ok((1, 95_367_431_640_625))
            );
            assert_eq!(
                reduce_decimal_to_rational(i128::from(i64::MAX) + 1, scale(0)),
                Err(DecimalRationalError::NumeratorOverflow)
            );
            assert_eq!(
                reduce_decimal_to_rational(1, scale(20)),
                Err(DecimalRationalError::DenominatorOverflow)
            );
        }
    }

    mod rational_to_f64_exact {
        use core::num::NonZeroU64;

        use crate::boundary::float::rational_to_f64_exact;

        #[test]
        fn divides_by_three_on_both_sides_of_significand_width() {
            for shift in [40_u64, 60] {
                let num = 1_i64 << shift;
                assert_eq!(
                    rational_to_f64_exact(num, NonZeroU64::new(3).unwrap()).to_bits(),
                    (f64::from_bits((1023 + shift) << 52) / 3.0).to_bits()
                );
            }
        }

        #[test]
        fn converts_exact_dyadics_ties_extremes_and_non_dyadics_without_double_rounding() {
            let nz = |d| NonZeroU64::new(d).unwrap();
            assert_eq!(rational_to_f64_exact(0, nz(1)).to_bits(), 0.0_f64.to_bits());
            assert_eq!(rational_to_f64_exact(0, nz(u64::MAX)).to_bits(), 0.0_f64.to_bits());
            // High-precision dyadic 59031/65536 = 0.9007415771484375 (unreduced numerator > 2^53).
            assert_eq!(
                rational_to_f64_exact(9_007_415_771_484_375, nz(10_000_000_000_000_000)).to_bits(),
                0.900_741_577_148_437_5_f64.to_bits()
            );
            assert_eq!(
                rational_to_f64_exact(-9_007_415_771_484_375, nz(10_000_000_000_000_000)).to_bits(),
                (-0.900_741_577_148_437_5_f64).to_bits()
            );
            assert_eq!(rational_to_f64_exact(1, nz(10)).to_bits(), 0.1_f64.to_bits());
            assert_eq!(rational_to_f64_exact(-3, nz(10)).to_bits(), (-0.3_f64).to_bits());
            // exp >= 0 with under == true (e.g. 5 / 3 -> mb=2, db=1, exp=1, 5 < 3<<1=6 -> exp=0)
            assert_eq!(rational_to_f64_exact(5, nz(3)).to_bits(), (5.0_f64 / 3.0_f64).to_bits());
            // exp >= 0 with under == false (e.g. 7 / 3 -> mb=2, db=1, exp=1, 7 >= 6)
            assert_eq!(rational_to_f64_exact(7, nz(3)).to_bits(), (7.0_f64 / 3.0_f64).to_bits());
            // shift < 0, carry-out q == 2^53 (i64::MAX / 1 rounds up to 2^63)
            assert_eq!(
                rational_to_f64_exact(i64::MAX, nz(1)).to_bits(),
                9_223_372_036_854_775_808.0_f64.to_bits()
            );
            assert_eq!(
                rational_to_f64_exact(i64::MIN, nz(1)).to_bits(),
                (-9_223_372_036_854_775_808.0_f64).to_bits()
            );
            // Exact half-ULP ties: round-to-nearest-even keeps even q, increments odd q.
            let two_53 = 1_i64 << 53;
            assert_eq!(
                rational_to_f64_exact(two_53 + 1, nz(2)).to_bits(),
                4_503_599_627_370_496.0_f64.to_bits()
            );
            assert_eq!(
                rational_to_f64_exact(two_53 + 3, nz(2)).to_bits(),
                4_503_599_627_370_498.0_f64.to_bits()
            );
            // Smallest magnitude 1 / u64::MAX (exp = -64, shift = 116).
            let tiny = rational_to_f64_exact(1, nz(u64::MAX));
            assert!(tiny.is_normal());
            assert!(tiny > 0.0);
            // Full-width denominator rounding (shift < 0 / large den_scaled):
            // 5 / (3 * 2^62) and -5 / (3 * 2^62) must round to nearest-even bit-identically.
            let big_den = nz(13_835_058_055_282_163_712);
            assert_eq!(rational_to_f64_exact(5, big_den).to_bits(), 0x3c1a_aaaa_aaaa_aaab);
            assert_eq!(rational_to_f64_exact(-5, big_den).to_bits(), 0xbc1a_aaaa_aaaa_aaab);
        }
    }

    mod assert_float_suffix_carrier {
        use crate::boundary::float::assert_float_suffix_carrier;

        #[test]
        fn accepts_matching_float_carriers_in_const_and_runtime_contexts() {
            const _: () = assert_float_suffix_carrier::<f32, f32>();
            const _: () = assert_float_suffix_carrier::<f64, f64>();
            assert_float_suffix_carrier::<f32, f32>();
            assert_float_suffix_carrier::<f64, f64>();
        }
    }

    mod f32_inward_bounds {
        use crate::boundary::float::f32_inward_bounds;

        #[test]
        fn clamps_positive_negative_and_subnormal_bounds_inward() {
            // Non-dyadic upper bound 0.1 rounds down below 0.1_f64.
            let (lo, hi) = f32_inward_bounds(0.0, 0.1);
            assert_eq!(lo.to_bits(), 0.0_f32.to_bits());
            assert!(core::primitive::f64::from(hi) <= 0.1);
            assert!(lo <= hi);

            // Non-dyadic lower bound 0.3 rounds up above 0.3_f64.
            let (lo3, hi3) = f32_inward_bounds(0.3, 1.0);
            assert!(core::primitive::f64::from(lo3) >= 0.3);
            assert_eq!(hi3.to_bits(), 1.0_f32.to_bits());

            // Non-dyadic lower bound 0.7 rounds down below 0.7_f64 (exercises f32_next_up on x > 0.0).
            let (lo7, hi7) = f32_inward_bounds(0.7, 1.0);
            assert!(core::primitive::f64::from(lo7) >= 0.7);
            assert_eq!(hi7.to_bits(), 1.0_f32.to_bits());

            // Non-dyadic upper bound -0.7 rounds up above -0.7_f64 (exercises f32_next_down on x < 0.0).
            let (neg_lo7, neg_hi7) = f32_inward_bounds(-1.0, -0.7);
            assert_eq!(neg_lo7.to_bits(), (-1.0_f32).to_bits());
            assert!(core::primitive::f64::from(neg_hi7) <= -0.7);

            // Negative non-dyadic bounds exercise x < 0.0 branches in next_up/next_down.
            let (neg_lo, neg_hi) = f32_inward_bounds(-0.3, -0.1);
            assert!(core::primitive::f64::from(neg_lo) >= -0.3);
            assert!(core::primitive::f64::from(neg_hi) <= -0.1);
            assert!(neg_lo < neg_hi);

            // Subnormal rounding around 0.0 exercises x == 0.0 branches in next_up/next_down.
            let (sub_lo, _) = f32_inward_bounds(1e-46, 1.0);
            assert_eq!(sub_lo.to_bits(), 1);
            let (_, sub_hi) = f32_inward_bounds(-1.0, -1e-46);
            assert_eq!(sub_hi.to_bits(), 0x8000_0001);

            // Exact uninhabited singleton 0.1..=0.1 produces lo > hi.
            let (empty_lo, empty_hi) = f32_inward_bounds(0.1, 0.1);
            assert!(empty_lo > empty_hi);

            // Adjacent f64 endpoints around representable f32 values must step strictly inward.
            for x in [0.0_f32, 0.25_f32, 1.0_f32, -0.25_f32, -1.0_f32, f32::from_bits(1)] {
                let xf = core::primitive::f64::from(x);
                let (lo_up, hi_up) =
                    f32_inward_bounds(xf.next_up(), core::primitive::f64::from(x.next_up()));
                assert_eq!(lo_up.to_bits(), x.next_up().to_bits());
                assert_eq!(hi_up.to_bits(), x.next_up().to_bits());
                let (lo_dn, hi_dn) =
                    f32_inward_bounds(core::primitive::f64::from(x.next_down()), xf.next_down());
                assert_eq!(lo_dn.to_bits(), x.next_down().to_bits());
                assert_eq!(hi_dn.to_bits(), x.next_down().to_bits());
                let (empty_a, empty_b) = f32_inward_bounds(
                    xf.next_up(),
                    core::primitive::f64::from(x.next_up()).next_down(),
                );
                assert!(empty_a > empty_b);
            }

            // Infinite, NaN, inverted, and out-of-f32-range inputs always yield finite bounds.
            assert_eq!(f32_inward_bounds(0.0, core::primitive::f64::INFINITY), (0.0_f32, f32::MAX));
            assert_eq!(
                f32_inward_bounds(core::primitive::f64::NEG_INFINITY, 0.0),
                (f32::MIN, 0.0_f32)
            );
            for (a, b) in [
                (core::primitive::f64::NAN, 1.0),
                (0.0, core::primitive::f64::NAN),
                (1.0, 0.0),
                (core::primitive::f64::INFINITY, core::primitive::f64::INFINITY),
                (core::primitive::f64::NEG_INFINITY, core::primitive::f64::NEG_INFINITY),
            ] {
                let (lo, hi) = f32_inward_bounds(a, b);
                assert!(lo.is_finite());
                assert!(hi.is_finite());
                assert!(lo > hi);
            }
        }
    }

    mod f32 {
        pub(super) mod float_carrier {
            pub(super) mod is_nan {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_nan_from_finite_and_infinite_f32() {
                    assert!(FloatCarrier::is_nan(core::primitive::f32::NAN));
                    assert!(!FloatCarrier::is_nan(0.0_f32));
                    assert!(!FloatCarrier::is_nan(core::primitive::f32::INFINITY));
                    assert!(!FloatCarrier::is_nan(core::primitive::f32::NEG_INFINITY));
                }
            }

            pub(super) mod is_infinite {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_infinities_from_finite_and_nan_f32() {
                    assert!(FloatCarrier::is_infinite(core::primitive::f32::INFINITY));
                    assert!(FloatCarrier::is_infinite(core::primitive::f32::NEG_INFINITY));
                    assert!(!FloatCarrier::is_infinite(0.0_f32));
                    assert!(!FloatCarrier::is_infinite(core::primitive::f32::NAN));
                }
            }

            pub(super) mod is_neg_zero {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_negative_zero_f32() {
                    assert!(FloatCarrier::is_neg_zero(-0.0_f32));
                    assert!(!FloatCarrier::is_neg_zero(0.0_f32));
                    assert!(!FloatCarrier::is_neg_zero(-1.0_f32));
                    assert!(!FloatCarrier::is_neg_zero(core::primitive::f32::NAN));
                }
            }

            pub(super) mod to_f64 {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn widens_f32_losslessly_to_f64() {
                    assert_eq!(FloatCarrier::to_f64(0.25_f32).to_bits(), 0.25_f64.to_bits());
                    assert_eq!(FloatCarrier::to_f64(-1.5_f32).to_bits(), (-1.5_f64).to_bits());
                    assert!(FloatCarrier::to_f64(core::primitive::f32::NAN).is_nan());
                }
            }

            pub(super) mod clamp_range_inward {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn clamps_f32_bounds_inward_in_f64() {
                    let (lo, hi) =
                        <core::primitive::f32 as FloatCarrier>::clamp_range_inward(0.0, 0.1);
                    assert_eq!(lo.to_bits(), 0.0_f64.to_bits());
                    assert!(hi <= 0.1);
                    assert!(lo <= hi);
                }
            }
        }
    }

    mod f64 {
        pub(super) mod float_carrier {
            pub(super) mod is_nan {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_nan_from_finite_and_infinite_f64() {
                    assert!(FloatCarrier::is_nan(core::primitive::f64::NAN));
                    assert!(!FloatCarrier::is_nan(0.0_f64));
                    assert!(!FloatCarrier::is_nan(core::primitive::f64::INFINITY));
                    assert!(!FloatCarrier::is_nan(core::primitive::f64::NEG_INFINITY));
                }
            }

            pub(super) mod is_infinite {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_infinities_from_finite_and_nan_f64() {
                    assert!(FloatCarrier::is_infinite(core::primitive::f64::INFINITY));
                    assert!(FloatCarrier::is_infinite(core::primitive::f64::NEG_INFINITY));
                    assert!(!FloatCarrier::is_infinite(0.0_f64));
                    assert!(!FloatCarrier::is_infinite(core::primitive::f64::NAN));
                }
            }

            pub(super) mod is_neg_zero {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn distinguishes_negative_zero_f64() {
                    assert!(FloatCarrier::is_neg_zero(-0.0_f64));
                    assert!(!FloatCarrier::is_neg_zero(0.0_f64));
                    assert!(!FloatCarrier::is_neg_zero(-1.0_f64));
                    assert!(!FloatCarrier::is_neg_zero(core::primitive::f64::NAN));
                }
            }

            pub(super) mod to_f64 {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn returns_f64_identity_bit_for_bit() {
                    assert_eq!(FloatCarrier::to_f64(0.5_f64).to_bits(), 0.5_f64.to_bits());
                    assert_eq!(FloatCarrier::to_f64(-0.0_f64).to_bits(), (-0.0_f64).to_bits());
                    assert!(FloatCarrier::to_f64(core::primitive::f64::NAN).is_nan());
                }
            }

            pub(super) mod clamp_range_inward {
                use crate::boundary::float::FloatCarrier;

                #[test]
                fn preserves_f64_bounds_identity() {
                    let (lo, hi) =
                        <core::primitive::f64 as FloatCarrier>::clamp_range_inward(0.0, 0.1);
                    assert_eq!(lo.to_bits(), 0.0_f64.to_bits());
                    assert_eq!(hi.to_bits(), 0.1_f64.to_bits());
                }
            }
        }
    }

    mod finite_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::float::FiniteError;

                #[test]
                fn formats_nan_and_infinite_messages() {
                    assert_eq!(
                        format!("{}", FiniteError::IsNan),
                        "floating-point value must not be NaN"
                    );
                    assert_eq!(
                        format!("{}", FiniteError::IsInfinite),
                        "floating-point value must be finite"
                    );
                    assert_eq!(
                        format!("{}", FiniteError::IsNegZero),
                        "floating-point value must not be negative zero"
                    );
                }
            }
        }
    }

    mod finite {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod t {
                    use crate::boundary::float::{Finite, FiniteError};
                    use crate::kernel::Predicate;

                    #[test]
                    fn accepts_finite_and_rejects_nan_infinities_and_neg_zero() {
                        assert!(Finite::check(&0.5_f32).is_ok());
                        assert!(Finite::check(&0.0_f64).is_ok());
                        assert_eq!(Finite::check(&-0.0_f32), Err(FiniteError::IsNegZero));
                        assert_eq!(Finite::check(&-0.0_f64), Err(FiniteError::IsNegZero));
                        assert_eq!(
                            Finite::check(&core::primitive::f32::NAN),
                            Err(FiniteError::IsNan)
                        );
                        assert_eq!(
                            Finite::check(&core::primitive::f64::NAN),
                            Err(FiniteError::IsNan)
                        );
                        assert_eq!(
                            Finite::check(&core::primitive::f32::INFINITY),
                            Err(FiniteError::IsInfinite)
                        );
                        assert_eq!(
                            Finite::check(&core::primitive::f64::NEG_INFINITY),
                            Err(FiniteError::IsInfinite)
                        );
                    }
                }
            }
        }
    }

    mod float_range_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::float::FloatRangeError;

                #[test]
                fn formats_all_error_variants() {
                    assert_eq!(
                        format!("{}", FloatRangeError::<core::primitive::f64>::IsNan),
                        "floating-point value must not be NaN"
                    );
                    assert_eq!(
                        format!("{}", FloatRangeError::<core::primitive::f64>::IsInfinite),
                        "floating-point value must be finite"
                    );
                    assert_eq!(
                        format!("{}", FloatRangeError::<core::primitive::f64>::IsNegZero),
                        "floating-point value must not be negative zero"
                    );
                    assert_eq!(
                        format!("{}", FloatRangeError::<core::primitive::f32>::IsNan),
                        "floating-point value must not be NaN"
                    );
                    assert_eq!(
                        format!("{}", FloatRangeError::<core::primitive::f32>::IsInfinite),
                        "floating-point value must be finite"
                    );
                    assert_eq!(
                        format!("{}", FloatRangeError::<core::primitive::f32>::IsNegZero),
                        "floating-point value must not be negative zero"
                    );
                    assert_eq!(
                        format!(
                            "{}",
                            FloatRangeError::BelowMin {
                                value: -1.0_f64,
                                bound: 0.0,
                                effective_f32: None,
                            }
                        ),
                        "value -1 is below the allowed minimum 0"
                    );
                    assert_eq!(
                        format!(
                            "{}",
                            FloatRangeError::AboveMax {
                                value: 2.0_f64,
                                bound: 1.0,
                                effective_f32: None,
                            }
                        ),
                        "value 2 exceeds the allowed maximum 1"
                    );
                    assert_eq!(
                        format!(
                            "{}",
                            FloatRangeError::BelowMin {
                                value: 0.24_f32,
                                bound: 0.25,
                                effective_f32: None,
                            }
                        ),
                        "value 0.24 is below the allowed minimum 0.25"
                    );
                    assert_eq!(
                        format!(
                            "{}",
                            FloatRangeError::AboveMax {
                                value: 0.76_f32,
                                bound: 0.75,
                                effective_f32: None,
                            }
                        ),
                        "value 0.76 exceeds the allowed maximum 0.75"
                    );
                    assert_eq!(
                        format!(
                            "{}",
                            FloatRangeError::BelowMin {
                                value: 0.7_f32,
                                bound: 0.7,
                                effective_f32: Some(0.700_000_05_f32),
                            }
                        ),
                        "value 0.7 is below the allowed minimum 0.7 \
                         (smallest representable f32: 0.70000005)"
                    );
                    assert_eq!(
                        format!(
                            "{}",
                            FloatRangeError::AboveMax {
                                value: 0.3_f32,
                                bound: 0.3,
                                effective_f32: Some(0.299_999_98_f32),
                            }
                        ),
                        "value 0.3 exceeds the allowed maximum 0.3 \
                         (largest representable f32: 0.29999998)"
                    );
                }
            }
        }
    }

    mod float_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod t {
                    use alloc::format;

                    use crate::boundary::float::{FloatInRange, FloatRangeError};
                    use crate::kernel::Predicate;

                    type UnitInterval = FloatInRange<0, 1, 1, 1>;
                    type QuarterToThreeQuarters = FloatInRange<1, 4, 3, 4>;
                    type TenthToThreeTenths = FloatInRange<1, 10, 3, 10>;
                    type SevenTenthsToNineTenths = FloatInRange<7, 10, 9, 10>;
                    type NegThreeTenthsToNegTenth = FloatInRange<-3, 10, -1, 10>;
                    type NegNineTenthsToNegSevenTenths = FloatInRange<-9, 10, -7, 10>;
                    type ZeroToF32Midpoint = FloatInRange<0, 1, 16_777_217, 16_777_216>;

                    #[test]
                    fn accepts_inclusive_bounds_and_rejects_nan_inf_and_out_of_range() {
                        assert!(UnitInterval::check(&0.0_f64).is_ok());
                        assert!(UnitInterval::check(&0.5_f64).is_ok());
                        assert!(UnitInterval::check(&1.0_f64).is_ok());
                        assert!(UnitInterval::check(&0.0_f32).is_ok());
                        assert!(UnitInterval::check(&1.0_f32).is_ok());

                        assert_eq!(
                            UnitInterval::check(&core::primitive::f64::NAN),
                            Err(FloatRangeError::IsNan)
                        );
                        assert_eq!(
                            UnitInterval::check(&core::primitive::f32::NAN),
                            Err(FloatRangeError::IsNan)
                        );
                        assert_eq!(
                            UnitInterval::check(&core::primitive::f64::NEG_INFINITY),
                            Err(FloatRangeError::IsInfinite)
                        );
                        assert_eq!(
                            UnitInterval::check(&core::primitive::f32::INFINITY),
                            Err(FloatRangeError::IsInfinite)
                        );
                        assert_eq!(
                            UnitInterval::check(&-0.1_f64),
                            Err(FloatRangeError::BelowMin {
                                value: -0.1_f64,
                                bound: 0.0,
                                effective_f32: None,
                            })
                        );
                        assert_eq!(
                            UnitInterval::check(&1.1_f64),
                            Err(FloatRangeError::AboveMax {
                                value: 1.1_f64,
                                bound: 1.0,
                                effective_f32: None,
                            })
                        );
                        assert!(QuarterToThreeQuarters::check(&0.25_f64).is_ok());
                        assert!(QuarterToThreeQuarters::check(&0.75_f64).is_ok());
                        assert_eq!(
                            QuarterToThreeQuarters::check(&0.24_f32),
                            Err(FloatRangeError::BelowMin {
                                value: 0.24_f32,
                                bound: 0.25,
                                effective_f32: None,
                            })
                        );
                        assert_eq!(
                            QuarterToThreeQuarters::check(&0.76_f32),
                            Err(FloatRangeError::AboveMax {
                                value: 0.76_f32,
                                bound: 0.75,
                                effective_f32: None,
                            })
                        );
                    }

                    #[test]
                    fn reports_effective_f32_bounds_for_positive_non_dyadic_intervals() {
                        assert!(TenthToThreeTenths::check(&0.1_f32).is_ok());
                        assert!(TenthToThreeTenths::check(&0.299_999_98_f32).is_ok());
                        let err_max = TenthToThreeTenths::check(&0.3_f32).unwrap_err();
                        assert_eq!(
                            err_max,
                            FloatRangeError::AboveMax {
                                value: 0.3_f32,
                                bound: 0.3,
                                effective_f32: Some(0.299_999_98_f32),
                            }
                        );
                        assert_eq!(
                            format!("{err_max}"),
                            "value 0.3 exceeds the allowed maximum 0.3 \
                             (largest representable f32: 0.29999998)"
                        );
                        assert_eq!(
                            TenthToThreeTenths::check(&0.09_f32),
                            Err(FloatRangeError::BelowMin {
                                value: 0.09_f32,
                                bound: 0.1,
                                effective_f32: Some(0.1_f32),
                            })
                        );
                        assert_eq!(
                            TenthToThreeTenths::check(&0.31_f64),
                            Err(FloatRangeError::AboveMax {
                                value: 0.31_f64,
                                bound: 0.3,
                                effective_f32: None,
                            })
                        );

                        assert!(SevenTenthsToNineTenths::check(&0.700_000_05_f32).is_ok());
                        assert!(SevenTenthsToNineTenths::check(&0.9_f32).is_ok());
                        let err_min = SevenTenthsToNineTenths::check(&0.7_f32).unwrap_err();
                        assert_eq!(
                            err_min,
                            FloatRangeError::BelowMin {
                                value: 0.7_f32,
                                bound: 0.7,
                                effective_f32: Some(0.700_000_05_f32),
                            }
                        );
                        assert_eq!(
                            format!("{err_min}"),
                            "value 0.7 is below the allowed minimum 0.7 \
                             (smallest representable f32: 0.70000005)"
                        );
                        assert_eq!(
                            SevenTenthsToNineTenths::check(&0.95_f32),
                            Err(FloatRangeError::AboveMax {
                                value: 0.95_f32,
                                bound: 0.9,
                                effective_f32: Some(0.9_f32),
                            })
                        );
                    }

                    #[test]
                    fn reports_effective_f32_bounds_for_midpoint_and_negative_intervals() {
                        // Exact f32 midpoint `1 + 2^-24` rounds to nearest-even `1.0_f32`,
                        // yet differs from `f64::from(1.0_f32)` so the effective endpoint is shown.
                        let midpoint = 1.0_f64 + (1.0_f64 / 16_777_216.0_f64);
                        assert!(ZeroToF32Midpoint::check(&1.0_f32).is_ok());
                        let next_up = 1.0_f32.next_up();
                        let midpoint_err = ZeroToF32Midpoint::check(&next_up).unwrap_err();
                        assert_eq!(
                            midpoint_err,
                            FloatRangeError::AboveMax {
                                value: next_up,
                                bound: midpoint,
                                effective_f32: Some(1.0_f32),
                            }
                        );
                        assert_eq!(
                            format!("{midpoint_err}"),
                            "value 1.0000001 exceeds the allowed maximum 1.0000000596046448 \
                             (largest representable f32: 1)"
                        );
                        assert_eq!(
                            ZeroToF32Midpoint::check(&-0.1_f32),
                            Err(FloatRangeError::BelowMin {
                                value: -0.1_f32,
                                bound: 0.0,
                                effective_f32: None,
                            })
                        );

                        // Negative non-dyadic bounds round inward symmetrically.
                        assert!(NegThreeTenthsToNegTenth::check(&-0.299_999_98_f32).is_ok());
                        assert!(NegThreeTenthsToNegTenth::check(&-0.1_f32).is_ok());
                        let err_neg_min = NegThreeTenthsToNegTenth::check(&-0.3_f32).unwrap_err();
                        assert_eq!(
                            err_neg_min,
                            FloatRangeError::BelowMin {
                                value: -0.3_f32,
                                bound: -0.3,
                                effective_f32: Some(-0.299_999_98_f32),
                            }
                        );
                        assert_eq!(
                            format!("{err_neg_min}"),
                            "value -0.3 is below the allowed minimum -0.3 \
                             (smallest representable f32: -0.29999998)"
                        );

                        assert!(NegNineTenthsToNegSevenTenths::check(&-0.9_f32).is_ok());
                        assert!(NegNineTenthsToNegSevenTenths::check(&-0.700_000_05_f32).is_ok());
                        let err_neg_max =
                            NegNineTenthsToNegSevenTenths::check(&-0.7_f32).unwrap_err();
                        assert_eq!(
                            err_neg_max,
                            FloatRangeError::AboveMax {
                                value: -0.7_f32,
                                bound: -0.7,
                                effective_f32: Some(-0.700_000_05_f32),
                            }
                        );
                        assert_eq!(
                            format!("{err_neg_max}"),
                            "value -0.7 exceeds the allowed maximum -0.7 \
                             (largest representable f32: -0.70000005)"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod reduce_decimal_to_rational {
        use proptest::prelude::*;

        use crate::boundary::float::{DecimalRationalError, reduce_decimal_to_rational};
        use crate::kernel::Refined;
        use crate::primitive::{AtMost, Within};

        #[test]
        fn reports_numerator_overflow_first_for_coprime_mantissas() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(1_i128..=1_000_000, any::<bool>(), 19_u32..=28), |(k, negative, s)| {
                let magnitude = (1_i128 << 63) + 10 * k + 1;
                let n = if negative { -magnitude } else { magnitude };
                let scale = Refined::<u32, AtMost<28>>::const_try_new(s).unwrap();
                assert_eq!(
                    reduce_decimal_to_rational(n, scale),
                    Err(DecimalRationalError::NumeratorOverflow)
                );
                Ok(())
            })
            .unwrap();
        }

        #[test]
        fn cancels_powers_of_two_at_the_negative_numerator_limit() {
            use proptest::test_runner::{Config, TestRunner};

            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(1_u32..=27), |shift| {
                let scale = Refined::<u32, AtMost<28>>::const_try_new(shift).unwrap();
                prop_assert_eq!(
                    reduce_decimal_to_rational(i128::from(i64::MIN) << shift, scale),
                    Ok((i64::MIN, 5_u64.pow(shift)))
                );
                Ok(())
            })
            .unwrap();
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_exact_rational_value_and_minimality_and_detects_overflow(
                mantissa in -1_000_000_i128..=1_000_000_i128,
                scale_tight in any::<Refined<u32, Within<0, 18>>>(),
            ) {
                let scale_u32 = *scale_tight.as_inner();
                let scale: Refined<u32, AtMost<28>> = scale_tight.weaken();
                let (num, den) = reduce_decimal_to_rational(mantissa, scale).unwrap();
                prop_assert!(den >= 1);
                prop_assert!(den == 1 || num % 10 != 0);
                prop_assert_eq!(
                    i128::from(num) * 10_i128.pow(scale_u32),
                    mantissa * i128::from(den)
                );

                let s0 = Refined::<u32, AtMost<28>>::const_try_new(0).unwrap();
                prop_assert_eq!(
                    reduce_decimal_to_rational(i128::from(i64::MAX) + 1, s0),
                    Err(DecimalRationalError::NumeratorOverflow)
                );
                let s20 = Refined::<u32, AtMost<28>>::const_try_new(20).unwrap();
                prop_assert_eq!(
                    reduce_decimal_to_rational(1, s20),
                    Err(DecimalRationalError::DenominatorOverflow)
                );
                // Dyadic 2^-20 (factor 5 cancellation) and 2^20 / 10^20 (factor 2 cancellation).
                let odd_k = (mantissa.abs() % 100) * 2 + 1;
                let (d_num, d_den) =
                    reduce_decimal_to_rational(odd_k * 5_i128.pow(20), s20).unwrap();
                prop_assert_eq!(i128::from(d_num), odd_k);
                prop_assert_eq!(d_den, 1_u64 << 20);
                let not5_k = (mantissa.abs() % 100) * 5 + 1;
                let (p_num, p_den) =
                    reduce_decimal_to_rational(not5_k * (1_i128 << 20), s20).unwrap();
                prop_assert_eq!(i128::from(p_num), not5_k);
                prop_assert_eq!(p_den, 5_u64.pow(20));
            }
        }
    }

    mod rational_to_f64_exact {
        use core::num::NonZeroU64;

        use proptest::prelude::*;

        use crate::boundary::float::rational_to_f64_exact;

        #[test]
        fn divides_exact_powers_by_odd_denominators() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(30_u32..=62, 1_u32..=15), |(shift, k)| {
                let den = 2 * k + 1;
                let num = 1_i64 << shift;
                let exact = f64::from_bits(u64::from(1023 + shift) << 52);
                assert_eq!(
                    rational_to_f64_exact(num, NonZeroU64::new(u64::from(den)).unwrap()).to_bits(),
                    (exact / f64::from(den)).to_bits()
                );
                Ok(())
            })
            .unwrap();
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_exact_division_on_53bit_rationals_and_is_monotone_on_full_i64_u64(
                small_num in -(1_i64 << 52)..=(1_i64 << 52),
                small_den in 1_u64..=(1_u64 << 52),
                full_num in proptest::prop_oneof![
                    1 => Just(0_i64),
                    1 => Just(i64::MIN),
                    1 => Just(i64::MAX),
                    9 => any::<i64>(),
                ],
                full_den in 1_u64..=u64::MAX,
            ) {
                // When |num| and den both fit exactly in f64 (<= 2^52), IEEE-754 division is single-rounded.
                let exact_small = rational_to_f64_exact(small_num, NonZeroU64::new(small_den).unwrap());
                #[allow(clippy::cast_precision_loss)]
                let ref_small = (small_num as f64) / (small_den as f64);
                prop_assert_eq!(exact_small.to_bits(), ref_small.to_bits());

                // Full i64 / NonZeroU64 always yields a finite f64 matching sign and odd/even symmetry.
                let den = NonZeroU64::new(full_den).unwrap();
                let val = rational_to_f64_exact(full_num, den);
                prop_assert!(val.is_finite());
                if full_num == 0 {
                    prop_assert_eq!(val.to_bits(), 0.0_f64.to_bits());
                } else {
                    prop_assert_eq!(val.is_sign_negative(), full_num < 0);
                    if full_num != i64::MIN {
                        prop_assert_eq!(rational_to_f64_exact(-full_num, den).to_bits(), (-val).to_bits());
                    }
                }

                // Deterministically exercise full-width den rounding, ties-to-even, and carry out of 53 bits:
                let big_den = NonZeroU64::new(13_835_058_055_282_163_712).unwrap();
                prop_assert_eq!(rational_to_f64_exact(5, big_den).to_bits(), 0x3c1a_aaaa_aaaa_aaab);
                prop_assert_eq!(rational_to_f64_exact(-5, big_den).to_bits(), 0xbc1a_aaaa_aaaa_aaab);
                let two_53 = 1_i64 << 53;
                prop_assert_eq!(
                    rational_to_f64_exact(two_53 + 1, NonZeroU64::new(2).unwrap()).to_bits(),
                    4_503_599_627_370_496.0_f64.to_bits()
                );
                prop_assert_eq!(
                    rational_to_f64_exact(two_53 + 3, NonZeroU64::new(2).unwrap()).to_bits(),
                    4_503_599_627_370_498.0_f64.to_bits()
                );
                prop_assert_eq!(
                    rational_to_f64_exact((1_i64 << 54) - 1, NonZeroU64::new(1).unwrap()).to_bits(),
                    18_014_398_509_481_984.0_f64.to_bits()
                );
                prop_assert_eq!(
                    rational_to_f64_exact(i64::MIN, NonZeroU64::new(1).unwrap()).to_bits(),
                    (-9_223_372_036_854_775_808.0_f64).to_bits()
                );
            }
        }
    }

    mod f32_inward_bounds {
        use proptest::prelude::*;

        use crate::boundary::float::f32_inward_bounds;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn inward_bounds_lie_inside_f64_interval_and_match_f32_membership(
                a in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 1_000.0),
                b in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 1_000.0),
                probe in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 1_000.0),
            ) {
                let (min, max) = if a <= b { (a, b) } else { (b, a) };
                let (lo, hi) = f32_inward_bounds(min, max);
                let probe_f64 = core::primitive::f64::from(probe);
                prop_assert_eq!(probe >= lo && probe <= hi, probe_f64 >= min && probe_f64 <= max);

                // Adjacent f64 steps around `probe` must step strictly inward to next_up / next_down.
                let (adj_lo, adj_hi) = f32_inward_bounds(
                    probe_f64.next_up(),
                    core::primitive::f64::from(probe.next_up()),
                );
                prop_assert_eq!(adj_lo.to_bits(), probe.next_up().to_bits());
                prop_assert_eq!(adj_hi.to_bits(), probe.next_up().to_bits());
                let (dn_lo, dn_hi) = f32_inward_bounds(
                    core::primitive::f64::from(probe.next_down()),
                    probe_f64.next_down(),
                );
                prop_assert_eq!(dn_lo.to_bits(), probe.next_down().to_bits());
                prop_assert_eq!(dn_hi.to_bits(), probe.next_down().to_bits());

                let (sub_lo, _) = f32_inward_bounds(1e-46, 1.0);
                prop_assert_eq!(sub_lo.to_bits(), 1);
                let (_, sub_hi) = f32_inward_bounds(-1.0, -1e-46);
                prop_assert_eq!(sub_hi.to_bits(), 0x8000_0001);
                let (neg_lo, neg_hi) = f32_inward_bounds(-0.3, -0.1);
                prop_assert!(core::primitive::f64::from(neg_lo) >= -0.3);
                prop_assert!(core::primitive::f64::from(neg_hi) <= -0.1);
                prop_assert_eq!(
                    f32_inward_bounds(0.0, core::primitive::f64::INFINITY),
                    (0.0_f32, core::primitive::f32::MAX)
                );
                prop_assert_eq!(
                    f32_inward_bounds(core::primitive::f64::NEG_INFINITY, 0.0),
                    (core::primitive::f32::MIN, 0.0_f32)
                );
                for (ea, eb) in [
                    (core::primitive::f64::NAN, 1.0),
                    (0.0, core::primitive::f64::NAN),
                    (1.0, 0.0),
                    (core::primitive::f64::INFINITY, core::primitive::f64::INFINITY),
                    (core::primitive::f64::NEG_INFINITY, core::primitive::f64::NEG_INFINITY),
                ] {
                    let (elo, ehi) = f32_inward_bounds(ea, eb);
                    prop_assert!(elo.is_finite());
                    prop_assert!(ehi.is_finite());
                    prop_assert!(elo > ehi);
                }
            }
        }
    }

    mod f32 {
        pub(super) mod float_carrier {
            pub(super) mod is_nan {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f32_is_nan(x in any::<core::primitive::f32>()) {
                        prop_assert_eq!(FloatCarrier::is_nan(x), x.is_nan());
                        prop_assert!(FloatCarrier::is_nan(core::primitive::f32::NAN));
                    }
                }
            }

            pub(super) mod is_infinite {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f32_is_infinite(x in any::<core::primitive::f32>()) {
                        prop_assert_eq!(FloatCarrier::is_infinite(x), x.is_infinite());
                        prop_assert!(FloatCarrier::is_infinite(core::primitive::f32::INFINITY));
                        prop_assert!(FloatCarrier::is_infinite(core::primitive::f32::NEG_INFINITY));
                    }
                }
            }

            pub(super) mod is_neg_zero {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f32_neg_zero_bits(x in any::<core::primitive::f32>()) {
                        prop_assert_eq!(
                            FloatCarrier::is_neg_zero(x),
                            x.to_bits() == (-0.0_f32).to_bits()
                        );
                        prop_assert!(FloatCarrier::is_neg_zero(-0.0_f32));
                        prop_assert!(!FloatCarrier::is_neg_zero(0.0_f32));
                    }
                }
            }

            pub(super) mod to_f64 {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn matches_f64_from_bit_for_bit(x in any::<core::primitive::f32>()) {
                        let widened = FloatCarrier::to_f64(x);
                        if x.is_nan() {
                            prop_assert!(widened.is_nan());
                        } else {
                            prop_assert_eq!(
                                widened.to_bits(),
                                core::primitive::f64::from(x).to_bits()
                            );
                        }
                    }
                }
            }

            pub(super) mod clamp_range_inward {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn clamps_arbitrary_f64_interval_inward_for_f32(
                        a in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 1_000.0),
                        b in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 1_000.0),
                    ) {
                        let (min, max) = if a <= b { (a, b) } else { (b, a) };
                        let (lo, hi) =
                            <core::primitive::f32 as FloatCarrier>::clamp_range_inward(min, max);
                        prop_assert!(lo >= min);
                        prop_assert!(hi <= max);
                    }
                }
            }
        }
    }

    mod f64 {
        pub(super) mod float_carrier {
            pub(super) mod is_nan {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f64_is_nan(x in any::<core::primitive::f64>()) {
                        prop_assert_eq!(FloatCarrier::is_nan(x), x.is_nan());
                        prop_assert!(FloatCarrier::is_nan(core::primitive::f64::NAN));
                    }
                }
            }

            pub(super) mod is_infinite {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f64_is_infinite(x in any::<core::primitive::f64>()) {
                        prop_assert_eq!(FloatCarrier::is_infinite(x), x.is_infinite());
                        prop_assert!(FloatCarrier::is_infinite(core::primitive::f64::INFINITY));
                        prop_assert!(FloatCarrier::is_infinite(core::primitive::f64::NEG_INFINITY));
                    }
                }
            }

            pub(super) mod is_neg_zero {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn agrees_with_f64_neg_zero_bits(x in any::<core::primitive::f64>()) {
                        prop_assert_eq!(
                            FloatCarrier::is_neg_zero(x),
                            x.to_bits() == (-0.0_f64).to_bits()
                        );
                        prop_assert!(FloatCarrier::is_neg_zero(-0.0_f64));
                        prop_assert!(!FloatCarrier::is_neg_zero(0.0_f64));
                    }
                }
            }

            pub(super) mod to_f64 {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn preserves_exact_bit_pattern(x in any::<core::primitive::f64>()) {
                        prop_assert_eq!(FloatCarrier::to_f64(x).to_bits(), x.to_bits());
                    }
                }
            }

            pub(super) mod clamp_range_inward {
                use proptest::prelude::*;

                use crate::boundary::float::FloatCarrier;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn returns_exact_f64_endpoints(
                        min in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 0.0),
                        max in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(0.0, 1_000.0),
                    ) {
                        let (lo, hi) =
                            <core::primitive::f64 as FloatCarrier>::clamp_range_inward(min, max);
                        prop_assert_eq!(lo.to_bits(), min.to_bits());
                        prop_assert_eq!(hi.to_bits(), max.to_bits());
                    }
                }
            }
        }
    }

    mod canonical_from_str {
        use alloc::format;

        use proptest::prelude::*;

        use crate::boundary::float::is_canonical_float_str;
        use crate::primitive::CanonicalFromStr;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn round_trips_display_for_canonical_f32_and_f64(
                x32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::finite_strategy(),
                x64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::finite_strategy(),
            ) {
                let s32 = format!("{x32}");
                prop_assert!(is_canonical_float_str(&s32));
                prop_assert_eq!(f32::canonical_from_str(&s32).unwrap().to_bits(), x32.to_bits());
                let s64 = format!("{x64}");
                prop_assert!(is_canonical_float_str(&s64));
                prop_assert_eq!(f64::canonical_from_str(&s64).unwrap().to_bits(), x64.to_bits());
                let plus = format!("+{s64}");
                let exp = format!("{s64}e0");
                prop_assert!(!is_canonical_float_str(&plus));
                prop_assert!(!is_canonical_float_str(&exp));
            }
        }
    }

    mod finite_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::float::FiniteError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_both_variants_deterministically(is_nan in any::<bool>()) {
                        let _ = is_nan;
                        prop_assert_eq!(
                            format!("{}", FiniteError::IsNan),
                            "floating-point value must not be NaN"
                        );
                        prop_assert_eq!(
                            format!("{}", FiniteError::IsInfinite),
                            "floating-point value must be finite"
                        );
                        prop_assert_eq!(
                            format!("{}", FiniteError::IsNegZero),
                            "floating-point value must not be negative zero"
                        );
                    }
                }
            }
        }
    }

    mod finite {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod t {
                    use proptest::prelude::*;

                    use crate::boundary::float::{Finite, FiniteError};
                    use crate::kernel::Predicate;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_finite_nan_infinities_and_neg_zero_for_f32_and_f64(
                            x32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::finite_strategy(),
                            x64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::finite_strategy(),
                        ) {
                            prop_assert!(Finite::check(&x32).is_ok());
                            prop_assert!(Finite::check(&x64).is_ok());
                            prop_assert_eq!(Finite::check(&-0.0_f32), Err(FiniteError::IsNegZero));
                            prop_assert_eq!(Finite::check(&-0.0_f64), Err(FiniteError::IsNegZero));
                            prop_assert_eq!(
                                Finite::check(&core::primitive::f32::NAN),
                                Err(FiniteError::IsNan)
                            );
                            prop_assert_eq!(
                                Finite::check(&core::primitive::f64::NAN),
                                Err(FiniteError::IsNan)
                            );
                            prop_assert_eq!(
                                Finite::check(&core::primitive::f32::INFINITY),
                                Err(FiniteError::IsInfinite)
                            );
                            prop_assert_eq!(
                                Finite::check(&core::primitive::f64::NEG_INFINITY),
                                Err(FiniteError::IsInfinite)
                            );
                        }
                    }
                }
            }
        }
    }

    mod float_range_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::float::FloatRangeError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn renders_all_variants_consistently(
                        low in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 0.0),
                        high in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(1.0, 1_000.0),
                        low32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, 0.0),
                        high32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(1.0, 1_000.0),
                    ) {
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::<core::primitive::f64>::IsNan),
                            "floating-point value must not be NaN"
                        );
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::<core::primitive::f64>::IsInfinite),
                            "floating-point value must be finite"
                        );
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::<core::primitive::f64>::IsNegZero),
                            "floating-point value must not be negative zero"
                        );
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::<core::primitive::f32>::IsNan),
                            "floating-point value must not be NaN"
                        );
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::<core::primitive::f32>::IsInfinite),
                            "floating-point value must be finite"
                        );
                        prop_assert_eq!(
                            format!("{}", FloatRangeError::<core::primitive::f32>::IsNegZero),
                            "floating-point value must not be negative zero"
                        );
                        prop_assert_eq!(
                            format!(
                                "{}",
                                FloatRangeError::BelowMin {
                                    value: low,
                                    bound: 0.0,
                                    effective_f32: None,
                                }
                            ),
                            format!("value {low} is below the allowed minimum 0")
                        );
                        prop_assert_eq!(
                            format!(
                                "{}",
                                FloatRangeError::AboveMax {
                                    value: high,
                                    bound: 1.0,
                                    effective_f32: None,
                                }
                            ),
                            format!("value {high} exceeds the allowed maximum 1")
                        );
                        prop_assert_eq!(
                            format!(
                                "{}",
                                FloatRangeError::BelowMin {
                                    value: low32,
                                    bound: 0.0,
                                    effective_f32: None,
                                }
                            ),
                            format!("value {low32} is below the allowed minimum 0")
                        );
                        prop_assert_eq!(
                            format!(
                                "{}",
                                FloatRangeError::AboveMax {
                                    value: high32,
                                    bound: 1.0,
                                    effective_f32: None,
                                }
                            ),
                            format!("value {high32} exceeds the allowed maximum 1")
                        );
                        prop_assert_eq!(
                            format!(
                                "{}",
                                FloatRangeError::BelowMin {
                                    value: low32,
                                    bound: 0.7,
                                    effective_f32: Some(0.700_000_05_f32),
                                }
                            ),
                            format!(
                                "value {low32} is below the allowed minimum 0.7 \
                                 (smallest representable f32: 0.70000005)"
                            )
                        );
                        prop_assert_eq!(
                            format!(
                                "{}",
                                FloatRangeError::AboveMax {
                                    value: high32,
                                    bound: 0.3,
                                    effective_f32: Some(0.299_999_98_f32),
                                }
                            ),
                            format!(
                                "value {high32} exceeds the allowed maximum 0.3 \
                                 (largest representable f32: 0.29999998)"
                            )
                        );
                    }
                }
            }
        }
    }

    mod float_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod t {
                    use proptest::prelude::*;

                    use crate::boundary::float::{FloatInRange, FloatRangeError};
                    use crate::kernel::Predicate;

                    type UnitInterval = FloatInRange<0, 1, 1, 1>;
                    type HalfToFiveHalves = FloatInRange<1, 2, 5, 2>;
                    type TenthToThreeTenths = FloatInRange<1, 10, 3, 10>;
                    type SevenTenthsToNineTenths = FloatInRange<7, 10, 9, 10>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_nan_inf_below_inside_and_above_for_f32_and_f64(
                            low64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, -0.000_1),
                            in64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(0.0, 1.0),
                            high64 in <core::primitive::f64 as crate::boundary::testing::FloatSample>::range_strategy(1.000_1, 1_000.0),
                            low32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(-1_000.0, -0.001),
                            in32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(0.0, 1.0),
                            high32 in <core::primitive::f32 as crate::boundary::testing::FloatSample>::range_strategy(1.001, 1_000.0),
                        ) {
                            prop_assert!(UnitInterval::check(&0.0_f64).is_ok());
                            prop_assert!(UnitInterval::check(&1.0_f64).is_ok());
                            prop_assert!(HalfToFiveHalves::check(&0.5_f64).is_ok());
                            prop_assert!(HalfToFiveHalves::check(&2.5_f64).is_ok());
                            prop_assert!(HalfToFiveHalves::check(&0.49_f64).is_err());
                            prop_assert!(HalfToFiveHalves::check(&2.51_f64).is_err());
                            prop_assert_eq!(
                                UnitInterval::check(&core::primitive::f64::NAN),
                                Err(FloatRangeError::IsNan)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&core::primitive::f64::INFINITY),
                                Err(FloatRangeError::IsInfinite)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&-0.0_f64),
                                Err(FloatRangeError::IsNegZero)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&low64),
                                Err(FloatRangeError::BelowMin {
                                    value: low64,
                                    bound: 0.0,
                                    effective_f32: None,
                                })
                            );
                            prop_assert!(UnitInterval::check(&in64).is_ok());
                            prop_assert_eq!(
                                UnitInterval::check(&high64),
                                Err(FloatRangeError::AboveMax {
                                    value: high64,
                                    bound: 1.0,
                                    effective_f32: None,
                                })
                            );

                            prop_assert_eq!(
                                UnitInterval::check(&core::primitive::f32::NAN),
                                Err(FloatRangeError::IsNan)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&core::primitive::f32::NEG_INFINITY),
                                Err(FloatRangeError::IsInfinite)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&-0.0_f32),
                                Err(FloatRangeError::IsNegZero)
                            );
                            prop_assert_eq!(
                                UnitInterval::check(&low32),
                                Err(FloatRangeError::BelowMin {
                                    value: low32,
                                    bound: 0.0,
                                    effective_f32: None,
                                })
                            );
                            prop_assert!(UnitInterval::check(&in32).is_ok());
                            prop_assert_eq!(
                                UnitInterval::check(&high32),
                                Err(FloatRangeError::AboveMax {
                                    value: high32,
                                    bound: 1.0,
                                    effective_f32: None,
                                })
                            );
                            prop_assert_eq!(
                                TenthToThreeTenths::check(&high32),
                                Err(FloatRangeError::AboveMax {
                                    value: high32,
                                    bound: 0.3,
                                    effective_f32: Some(0.299_999_98_f32),
                                })
                            );
                            prop_assert_eq!(
                                SevenTenthsToNineTenths::check(&low32),
                                Err(FloatRangeError::BelowMin {
                                    value: low32,
                                    bound: 0.7,
                                    effective_f32: Some(0.700_000_05_f32),
                                })
                            );
                        }
                    }
                }
            }
        }
    }
}

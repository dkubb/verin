//! Quarantined `rust_decimal::Decimal` range and scale predicates.

use core::error::Error;
use core::fmt::{self, Display, Formatter};

use rust_decimal::Decimal;

use crate::kernel::sealed::Sealed;
use crate::kernel::{Gate, Predicate, Refined, Value, force_gate};
use crate::primitive::numeric::{AtMost, CanonicalFromStr};

/// Verified decimal fractional scale in `0..=28`.
pub(crate) type DecimalScale = Refined<u32, AtMost<28>>;

impl crate::kernel::ValueSeal for Decimal {}
impl Value for Decimal {
    const __VERIN_BOUNDARY_FLAGS: u8 = crate::kernel::VALUE_FLAG_RAW_CARRIER;
}

/// Maximum unsigned 96-bit mantissa supported by `rust_decimal::Decimal`.
pub use crate::DECIMAL_MAX_MANTISSA;
/// Maximum scale supported by `rust_decimal::Decimal`.
pub use crate::DECIMAL_MAX_SCALE;

const POW10: [i128; 29] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
    1_000_000_000,
    10_000_000_000,
    100_000_000_000,
    1_000_000_000_000,
    10_000_000_000_000,
    100_000_000_000_000,
    1_000_000_000_000_000,
    10_000_000_000_000_000,
    100_000_000_000_000_000,
    1_000_000_000_000_000_000,
    10_000_000_000_000_000_000,
    100_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000_000_000,
];

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub(crate) const fn pow10(exp: DecimalScale) -> i128 {
    POW10[*exp.as_inner() as usize]
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub(crate) const fn decimal_le(
    a_mant: i128,
    a_scale: DecimalScale,
    b_mant: i128,
    b_scale: DecimalScale,
) -> bool {
    let a_s = *a_scale.as_inner();
    let b_s = *b_scale.as_inner();
    let a_div = pow10(a_scale);
    let b_div = pow10(b_scale);
    let a_int = a_mant / a_div;
    let b_int = b_mant / b_div;
    let a_frac = (a_mant % a_div) * POW10[(DECIMAL_MAX_SCALE - a_s) as usize];
    let b_frac = (b_mant % b_div) * POW10[(DECIMAL_MAX_SCALE - b_s) as usize];
    a_int < b_int || (a_int == b_int && a_frac <= b_frac)
}

/// Return `true` iff at least one `rust_decimal::Decimal` with
/// `scale <= max_allowed_scale` lies in the inclusive range
/// `[min_mant / 10^min_scale, max_mant / 10^max_scale]`.
#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
pub(crate) const fn decimal_range_has_scale_witness(
    min_mant: i128,
    min_scale: DecimalScale,
    max_mant: i128,
    max_scale: DecimalScale,
    max_allowed_scale: DecimalScale,
) -> bool {
    if !decimal_le(min_mant, min_scale, max_mant, max_scale) {
        return false;
    }
    let min_s = *min_scale.as_inner();
    let max_s = *max_scale.as_inner();
    let allowed_s = *max_allowed_scale.as_inner();
    if min_s <= allowed_s || max_s <= allowed_s {
        return true;
    }
    let min_div = POW10[(min_s - allowed_s) as usize];
    let min_q = min_mant / min_div;
    let lo = if min_mant % min_div > 0 { min_q + 1 } else { min_q };

    let max_div = POW10[(max_s - allowed_s) as usize];
    let max_q = max_mant / max_div;
    let hi = if max_mant % max_div < 0 { max_q - 1 } else { max_q };

    lo <= hi
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
#[allow(missing_docs)]
mod verus_decimal {
    use vstd::prelude::*;

    use super::DecimalScale;

    verus! {
        pub const VERUS_DECIMAL_MAX_MANTISSA: u128 = 79_228_162_514_264_337_593_543_950_335;
        pub const VERUS_DECIMAL_MAX_SCALE: u32 = 28;
        pub const VERUS_POW10: [i128; 29] = [
            1,
            10,
            100,
            1_000,
            10_000,
            100_000,
            1_000_000,
            10_000_000,
            100_000_000,
            1_000_000_000,
            10_000_000_000,
            100_000_000_000,
            1_000_000_000_000,
            10_000_000_000_000,
            100_000_000_000_000,
            1_000_000_000_000_000,
            10_000_000_000_000_000,
            100_000_000_000_000_000,
            1_000_000_000_000_000_000,
            10_000_000_000_000_000_000,
            100_000_000_000_000_000_000,
            1_000_000_000_000_000_000_000,
            10_000_000_000_000_000_000_000,
            100_000_000_000_000_000_000_000,
            1_000_000_000_000_000_000_000_000,
            10_000_000_000_000_000_000_000_000,
            100_000_000_000_000_000_000_000_000,
            1_000_000_000_000_000_000_000_000_000,
            10_000_000_000_000_000_000_000_000_000,
        ];

        /// Mathematical power `10^exp` over unbounded integers.
        pub open spec fn spec_pow10(exp: nat) -> int
            decreases exp,
        {
            if exp == 0 {
                1
            } else {
                10 * spec_pow10((exp - 1) as nat)
            }
        }

        /// Exact rational value `mant / 10^scale` scaled by `10^28` into `int`.
        pub open spec fn spec_decimal_scaled(mant: int, scale: nat) -> int {
            mant * spec_pow10((VERUS_DECIMAL_MAX_SCALE as nat - scale) as nat)
        }

        /// Predicate stating `mant` fits within `rust_decimal::Decimal`'s signed 96-bit range.
        pub open spec fn spec_in_96bit_range(mant: int) -> bool {
            -(VERUS_DECIMAL_MAX_MANTISSA as int) <= mant && mant <= (VERUS_DECIMAL_MAX_MANTISSA as int)
        }

        pub proof fn lemma_pow10_pos(exp: nat)
            ensures
                spec_pow10(exp) >= 1,
            decreases exp,
        {
            if exp > 0 {
                lemma_pow10_pos((exp - 1) as nat);
            }
        }

        pub proof fn lemma_pow10_add(a: nat, b: nat)
            ensures
                spec_pow10(a + b) == spec_pow10(a) * spec_pow10(b),
            decreases a,
        {
            if a == 0 {
                assert(0nat + b == b);
            } else {
                lemma_pow10_add((a - 1) as nat, b);
                assert(((a - 1) as nat) + b == (a + b - 1) as nat);
                assert(10 * (spec_pow10((a - 1) as nat) * spec_pow10(b))
                    == (10 * spec_pow10((a - 1) as nat)) * spec_pow10(b)) by (nonlinear_arith);
            }
        }

        pub proof fn lemma_pow10_table(exp: u32)
            requires
                exp <= VERUS_DECIMAL_MAX_SCALE,
            ensures
                VERUS_POW10[exp as int] as int == spec_pow10(exp as nat),
        {
            reveal_with_fuel(spec_pow10, 29);
        }

        /// Verus-verified O(1) `10^exp` lookup for `exp <= 28`.
        const fn pow10_raw(exp: u32) -> (out: i128)
            requires
                exp <= VERUS_DECIMAL_MAX_SCALE,
            ensures
                out as int == spec_pow10(exp as nat),
                out >= 1,
        {
            proof {
                lemma_pow10_table(exp);
                lemma_pow10_pos(exp as nat);
            }
            VERUS_POW10[exp as usize]
        }

        /// Verus-verified O(1) `10^exp` lookup for a refined `DecimalScale`.
        pub(crate) const fn pow10(exp: DecimalScale) -> (out: i128)
            requires
                exp.spec_inner() <= VERUS_DECIMAL_MAX_SCALE,
            ensures
                out as int == spec_pow10(exp.spec_inner() as nat),
                out >= 1,
        {
            pow10_raw(*exp.as_inner())
        }

        /// Exact truncating signed division/remainder for `d > 0` and `m != i128::MIN`,
        /// proved directly over unsigned `u128` Euclidean division.
        const fn trunc_div_rem(m: i128, d: i128) -> (out: (i128, i128))
            requires
                d > 0,
                m > i128::MIN,
            ensures
                (m as int) == (out.0 as int) * (d as int) + (out.1 as int),
                -(d as int) < (out.1 as int) && (out.1 as int) < (d as int),
                (m as int) >= 0 ==> (0 <= (out.1 as int) && (out.1 as int) < (d as int) && (out.0 as int) >= 0),
                (m as int) <= 0 ==> (-(d as int) < (out.1 as int) && (out.1 as int) <= 0 && (out.0 as int) <= 0),
                (out.0 as int) > 0 ==> (m as int) > 0,
                (out.0 as int) < 0 ==> (m as int) < 0,
                (out.0 as int) >= -(VERUS_DECIMAL_MAX_MANTISSA as int) || !spec_in_96bit_range(m as int),
                (out.0 as int) <= (VERUS_DECIMAL_MAX_MANTISSA as int) || !spec_in_96bit_range(m as int),
        {
            let du = d as u128;
            if m >= 0 {
                let mu = m as u128;
                let q = (mu / du) as i128;
                let r = (mu % du) as i128;
                proof {
                    assert((mu as int) == (q as int) * (du as int) + (r as int)
                        && 0 <= (r as int) && (r as int) < (du as int)
                        && (q as int) >= 0 && (q as int) <= (mu as int))
                        by (nonlinear_arith)
                        requires
                            du > 0,
                            q as int == (mu as int) / (du as int),
                            r as int == (mu as int) % (du as int),
                    ;
                }
                (q, r)
            } else {
                let mu = (-m) as u128;
                let uq = mu / du;
                let ur = mu % du;
                proof {
                    assert((mu as int) == (uq as int) * (du as int) + (ur as int)
                        && 0 <= (ur as int) && (ur as int) < (du as int)
                        && (uq as int) >= 0 && (uq as int) <= (mu as int))
                        by (nonlinear_arith)
                        requires
                            du > 0,
                            uq as int == (mu as int) / (du as int),
                            ur as int == (mu as int) % (du as int),
                    ;
                }
                let q = -(uq as i128);
                let r = -(ur as i128);
                proof {
                    assert((m as int) == (q as int) * (d as int) + (r as int)) by (nonlinear_arith)
                        requires
                            (mu as int) == -(m as int),
                            (q as int) == -(uq as int),
                            (r as int) == -(ur as int),
                            (du as int) == (d as int),
                            (mu as int) == (uq as int) * (du as int) + (ur as int),
                    ;
                }
                (q, r)
            }
        }

        /// Proof that truncating division `(q, r) = trunc_div_rem(m, d)` splits `m * 10^(28 - s)`
        /// into `q * 10^28 + r * 10^(28 - s)` with sign-consistent remainder and no overflow.
        proof fn lemma_decimal_split(
            mant: i128,
            scale: u32,
            div: i128,
            rem_mul: i128,
            q_val: i128,
            r_val: i128,
        )
            requires
                scale <= VERUS_DECIMAL_MAX_SCALE,
                spec_in_96bit_range(mant as int),
                div as int == spec_pow10(scale as nat),
                rem_mul as int == spec_pow10((VERUS_DECIMAL_MAX_SCALE - scale) as nat),
                (mant as int) == (q_val as int) * (div as int) + (r_val as int),
                -(div as int) < (r_val as int) && (r_val as int) < (div as int),
                (mant as int) >= 0 ==> (0 <= (r_val as int) && (r_val as int) < (div as int)),
                (mant as int) <= 0 ==> (-(div as int) < (r_val as int) && (r_val as int) <= 0),
                (q_val as int) > 0 ==> (mant as int) > 0,
                (q_val as int) < 0 ==> (mant as int) < 0,
            ensures
                ({
                    let q: int = q_val as int;
                    let r: int = r_val as int;
                    let frac: int = r * (rem_mul as int);
                    let scaled: int = spec_decimal_scaled(mant as int, scale as nat);
                    scaled == q * spec_pow10(VERUS_DECIMAL_MAX_SCALE as nat) + frac
                    && -spec_pow10(VERUS_DECIMAL_MAX_SCALE as nat) < frac
                    && frac < spec_pow10(VERUS_DECIMAL_MAX_SCALE as nat)
                    && (q > 0 ==> frac >= 0)
                    && (q < 0 ==> frac <= 0)
                    && (i128::MIN as int) <= frac && frac <= (i128::MAX as int)
                }),
        {
            let q: int = q_val as int;
            let r: int = r_val as int;
            let d: int = div as int;
            let m: int = rem_mul as int;
            let p: int = spec_pow10(VERUS_DECIMAL_MAX_SCALE as nat);
            lemma_pow10_pos(scale as nat);
            lemma_pow10_pos((VERUS_DECIMAL_MAX_SCALE - scale) as nat);
            lemma_pow10_add(scale as nat, (VERUS_DECIMAL_MAX_SCALE - scale) as nat);
            assert(d * m == p);
            lemma_pow10_table(VERUS_DECIMAL_MAX_SCALE);
            assert(p == 10_000_000_000_000_000_000_000_000_000int);
            assert((mant as int) * m == q * p + r * m) by (nonlinear_arith)
                requires
                    (mant as int) == q * d + r,
                    d * m == p,
            ;
            assert(-p < r * m && r * m < p) by (nonlinear_arith)
                requires
                    m >= 1,
                    d * m == p,
                    -d < r && r < d,
            ;
            assert(r >= 0 ==> r * m >= 0) by (nonlinear_arith)
                requires
                    m >= 1,
            ;
            assert(r <= 0 ==> r * m <= 0) by (nonlinear_arith)
                requires
                    m >= 1,
            ;
        }

        /// Verus-verified overflow-free exact ordering over all 96-bit `Decimal` bounds.
        pub(crate) const fn decimal_le(
            a_mant: i128,
            a_scale: DecimalScale,
            b_mant: i128,
            b_scale: DecimalScale,
        ) -> (out: bool)
            requires
                a_scale.spec_inner() <= VERUS_DECIMAL_MAX_SCALE,
                b_scale.spec_inner() <= VERUS_DECIMAL_MAX_SCALE,
                spec_in_96bit_range(a_mant as int),
                spec_in_96bit_range(b_mant as int),
            ensures
                out <==> (
                    spec_decimal_scaled(a_mant as int, a_scale.spec_inner() as nat)
                    <= spec_decimal_scaled(b_mant as int, b_scale.spec_inner() as nat)
                ),
        {
            let a_s = *a_scale.as_inner();
            let b_s = *b_scale.as_inner();
            let a_div = pow10_raw(a_s);
            let b_div = pow10_raw(b_s);
            let a_rem_mul = pow10_raw(VERUS_DECIMAL_MAX_SCALE - a_s);
            let b_rem_mul = pow10_raw(VERUS_DECIMAL_MAX_SCALE - b_s);
            let (a_int, a_rem) = trunc_div_rem(a_mant, a_div);
            let (b_int, b_rem) = trunc_div_rem(b_mant, b_div);
            proof {
                lemma_decimal_split(a_mant, a_s, a_div, a_rem_mul, a_int, a_rem);
                lemma_decimal_split(b_mant, b_s, b_div, b_rem_mul, b_int, b_rem);
            }
            let a_frac = a_rem * a_rem_mul;
            let b_frac = b_rem * b_rem_mul;
            let out = a_int < b_int || (a_int == b_int && a_frac <= b_frac);
            proof {
                let p = spec_pow10(VERUS_DECIMAL_MAX_SCALE as nat);
                let sa = spec_decimal_scaled(a_mant as int, a_s as nat);
                let sb = spec_decimal_scaled(b_mant as int, b_s as nat);
                assert(sa == (a_int as int) * p + (a_frac as int));
                assert(sb == (b_int as int) * p + (b_frac as int));
                if a_int < b_int {
                    assert(sa < sb) by (nonlinear_arith)
                        requires
                            p >= 1,
                            sa == (a_int as int) * p + (a_frac as int),
                            sb == (b_int as int) * p + (b_frac as int),
                            (a_int as int) < (b_int as int),
                            -p < (a_frac as int) && (a_frac as int) < p,
                            -p < (b_frac as int) && (b_frac as int) < p,
                            (a_int as int) < 0 ==> (a_frac as int) <= 0,
                            (b_int as int) > 0 ==> (b_frac as int) >= 0,
                    ;
                } else if a_int > b_int {
                    assert(sa > sb) by (nonlinear_arith)
                        requires
                            p >= 1,
                            sa == (a_int as int) * p + (a_frac as int),
                            sb == (b_int as int) * p + (b_frac as int),
                            (a_int as int) > (b_int as int),
                            -p < (a_frac as int) && (a_frac as int) < p,
                            -p < (b_frac as int) && (b_frac as int) < p,
                            (b_int as int) < 0 ==> (b_frac as int) <= 0,
                            (a_int as int) > 0 ==> (a_frac as int) >= 0,
                    ;
                }
            }
            out
        }

        /// Verus-verified exact inhabitance witness check for `DecimalInRange` + `DecimalMaxScale`.
        pub(crate) const fn decimal_range_has_scale_witness(
            min_mant: i128,
            min_scale: DecimalScale,
            max_mant: i128,
            max_scale: DecimalScale,
            max_allowed_scale: DecimalScale,
        ) -> (out: bool)
            requires
                min_scale.spec_inner() <= VERUS_DECIMAL_MAX_SCALE,
                max_scale.spec_inner() <= VERUS_DECIMAL_MAX_SCALE,
                max_allowed_scale.spec_inner() <= VERUS_DECIMAL_MAX_SCALE,
                spec_in_96bit_range(min_mant as int),
                spec_in_96bit_range(max_mant as int),
            ensures
                out <==> exists|k: int, s: nat|
                    s <= max_allowed_scale.spec_inner() as nat
                    && spec_in_96bit_range(k)
                    && spec_decimal_scaled(min_mant as int, min_scale.spec_inner() as nat)
                        <= #[trigger] spec_decimal_scaled(k, s)
                    && spec_decimal_scaled(k, s)
                        <= spec_decimal_scaled(max_mant as int, max_scale.spec_inner() as nat),
        {
            if !decimal_le(min_mant, min_scale, max_mant, max_scale) {
                return false;
            }
            let min_s = *min_scale.as_inner();
            let max_s = *max_scale.as_inner();
            let max_allowed_s = *max_allowed_scale.as_inner();
            if min_s <= max_allowed_s {
                proof {
                    let k: int = min_mant as int;
                    let s: nat = min_s as nat;
                    assert(spec_decimal_scaled(min_mant as int, min_s as nat)
                        <= spec_decimal_scaled(k, s));
                }
                return true;
            }
            if max_s <= max_allowed_s {
                proof {
                    let k: int = max_mant as int;
                    let s: nat = max_s as nat;
                    assert(spec_decimal_scaled(k, s)
                        <= spec_decimal_scaled(max_mant as int, max_s as nat));
                }
                return true;
            }
            let min_div = pow10_raw(min_s - max_allowed_s);
            let (min_q, min_r) = trunc_div_rem(min_mant, min_div);
            let lo = if min_r > 0 { min_q + 1 } else { min_q };

            let max_div = pow10_raw(max_s - max_allowed_s);
            let (max_q, max_r) = trunc_div_rem(max_mant, max_div);
            let hi = if max_r < 0 { max_q - 1 } else { max_q };

            let out = lo <= hi;
            proof {
                let min_scale = min_s;
                let max_scale = max_s;
                let max_allowed_scale = max_allowed_s;
                let s_allowed: nat = max_allowed_scale as nat;
                let d_min: int = min_div as int;
                let d_max: int = max_div as int;
                let p_allowed: int = spec_pow10((VERUS_DECIMAL_MAX_SCALE - max_allowed_scale) as nat);
                let p_min: int = spec_pow10((VERUS_DECIMAL_MAX_SCALE - min_scale) as nat);
                let p_max: int = spec_pow10((VERUS_DECIMAL_MAX_SCALE - max_scale) as nat);
                lemma_pow10_pos((VERUS_DECIMAL_MAX_SCALE - max_allowed_scale) as nat);
                lemma_pow10_pos((VERUS_DECIMAL_MAX_SCALE - min_scale) as nat);
                lemma_pow10_pos((VERUS_DECIMAL_MAX_SCALE - max_scale) as nat);
                lemma_pow10_add((min_scale - max_allowed_scale) as nat, (VERUS_DECIMAL_MAX_SCALE - min_scale) as nat);
                lemma_pow10_add((max_scale - max_allowed_scale) as nat, (VERUS_DECIMAL_MAX_SCALE - max_scale) as nat);
                assert(d_min * p_min == p_allowed);
                assert(d_max * p_max == p_allowed);
                assert(d_min >= 10) by {
                    lemma_pow10_pos((min_scale - max_allowed_scale - 1) as nat);
                };
                assert(d_max >= 10) by {
                    lemma_pow10_pos((max_scale - max_allowed_scale - 1) as nat);
                };
                assert((lo as int) * d_min >= (min_mant as int)
                    && ((lo as int) - 1) * d_min < (min_mant as int)) by (nonlinear_arith)
                    requires
                        d_min >= 10,
                        (min_mant as int) == (min_q as int) * d_min + (min_r as int),
                        -d_min < (min_r as int) && (min_r as int) < d_min,
                        (lo as int) == if (min_r as int) > 0 { (min_q as int) + 1 } else { min_q as int },
                ;
                assert((hi as int) * d_max <= (max_mant as int)
                    && ((hi as int) + 1) * d_max > (max_mant as int)) by (nonlinear_arith)
                    requires
                        d_max >= 10,
                        (max_mant as int) == (max_q as int) * d_max + (max_r as int),
                        -d_max < (max_r as int) && (max_r as int) < d_max,
                        (hi as int) == if (max_r as int) < 0 { (max_q as int) - 1 } else { max_q as int },
                ;
                let s_min: int = spec_decimal_scaled(min_mant as int, min_scale as nat);
                let s_max: int = spec_decimal_scaled(max_mant as int, max_scale as nat);
                if out {
                    let s_lo: int = spec_decimal_scaled(lo as int, s_allowed);
                    let max_m_bound: int = VERUS_DECIMAL_MAX_MANTISSA as int;
                    assert(-max_m_bound <= (lo as int) && (lo as int) <= max_m_bound)
                        by (nonlinear_arith)
                        requires
                            d_min >= 10,
                            max_m_bound == 79_228_162_514_264_337_593_543_950_335int,
                            -max_m_bound <= (min_mant as int) && (min_mant as int) <= max_m_bound,
                            (min_mant as int) == (min_q as int) * d_min + (min_r as int),
                            -d_min < (min_r as int) && (min_r as int) < d_min,
                            (lo as int) == if (min_r as int) > 0 { (min_q as int) + 1 } else { min_q as int },
                    ;
                    assert(s_min <= s_lo) by (nonlinear_arith)
                        requires
                            p_min >= 1,
                            d_min * p_min == p_allowed,
                            s_min == (min_mant as int) * p_min,
                            s_lo == (lo as int) * p_allowed,
                            (lo as int) * d_min >= (min_mant as int),
                    ;
                    assert(s_lo <= s_max) by (nonlinear_arith)
                        requires
                            p_max >= 1,
                            p_allowed >= 1,
                            d_max * p_max == p_allowed,
                            s_lo == (lo as int) * p_allowed,
                            s_max == (max_mant as int) * p_max,
                            (lo as int) <= (hi as int),
                            (hi as int) * d_max <= (max_mant as int),
                    ;
                    assert(spec_in_96bit_range(lo as int));
                    assert(spec_decimal_scaled(min_mant as int, min_scale as nat)
                        <= spec_decimal_scaled(lo as int, s_allowed));
                    assert(spec_decimal_scaled(lo as int, s_allowed)
                        <= spec_decimal_scaled(max_mant as int, max_scale as nat));
                } else {
                    assert forall|k: int, s: nat|
                        s <= s_allowed
                        && spec_in_96bit_range(k)
                        && spec_decimal_scaled(min_mant as int, min_scale as nat)
                            <= #[trigger] spec_decimal_scaled(k, s)
                        implies
                            !(spec_decimal_scaled(k, s)
                                <= spec_decimal_scaled(max_mant as int, max_scale as nat))
                    by {
                        let lift: int = spec_pow10((s_allowed - s) as nat);
                        let p_k: int = spec_pow10((VERUS_DECIMAL_MAX_SCALE as nat - s) as nat);
                        let s_k: int = spec_decimal_scaled(k, s);
                        lemma_pow10_pos((s_allowed - s) as nat);
                        lemma_pow10_add((s_allowed - s) as nat, (VERUS_DECIMAL_MAX_SCALE - max_allowed_scale) as nat);
                        assert(lift * p_allowed == p_k);
                        let k_lifted: int = k * lift;
                        assert(s_k == k_lifted * p_allowed) by (nonlinear_arith)
                            requires
                                s_k == k * p_k,
                                lift * p_allowed == p_k,
                                k_lifted == k * lift,
                        ;
                        assert(k_lifted >= (lo as int)) by (nonlinear_arith)
                            requires
                                d_min >= 10,
                                p_min >= 1,
                                d_min * p_min == p_allowed,
                                s_min == (min_mant as int) * p_min,
                                s_k == k_lifted * p_allowed,
                                s_min <= s_k,
                                ((lo as int) - 1) * d_min < (min_mant as int),
                        ;
                        assert(k_lifted >= (hi as int) + 1);
                        assert(s_k > s_max) by (nonlinear_arith)
                            requires
                                d_max >= 10,
                                p_max >= 1,
                                d_max * p_max == p_allowed,
                                s_k == k_lifted * p_allowed,
                                s_max == (max_mant as int) * p_max,
                                k_lifted >= (hi as int) + 1,
                                ((hi as int) + 1) * d_max > (max_mant as int),
                        ;
                    };
                }
            }
            out
        }
    }

    const _: () = {
        assert!(VERUS_DECIMAL_MAX_MANTISSA == super::DECIMAL_MAX_MANTISSA);
        assert!(VERUS_DECIMAL_MAX_SCALE == super::DECIMAL_MAX_SCALE);
        let mut i = 0;
        while i < 29 {
            assert!(VERUS_POW10[i] == super::POW10[i]);
            i += 1;
        }
    };
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
pub(crate) use verus_decimal::{decimal_le, decimal_range_has_scale_witness, pow10};

/// Compile-time gate validating that a `DecimalInRange` + `DecimalMaxScale`
/// combination is inhabited by at least one `Decimal` value.
pub struct DecimalRangeScaleGate<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
    const MAX_ALLOWED_SCALE: u32,
>;

impl<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
    const MAX_ALLOWED_SCALE: u32,
> Sealed for DecimalRangeScaleGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE, MAX_ALLOWED_SCALE>
{
}

impl<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
    const MAX_ALLOWED_SCALE: u32,
> Gate for DecimalRangeScaleGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE, MAX_ALLOWED_SCALE>
{
    const VALID: () = {
        force_gate::<DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>>();
        force_gate::<DecimalScaleGate<MAX_ALLOWED_SCALE>>();
        let (Ok(min_s), Ok(max_s), Ok(allowed_s)) = (
            DecimalScale::const_try_new(MIN_SCALE),
            DecimalScale::const_try_new(MAX_SCALE),
            DecimalScale::const_try_new(MAX_ALLOWED_SCALE),
        ) else {
            panic!("decimal scale must be <= 28");
        };
        assert!(
            decimal_range_has_scale_witness(MIN_MANT, min_s, MAX_MANT, max_s, allowed_s),
            "decimal range has no representable value within max_scale"
        );
    };
}

/// Compile-time gate validating `DecimalInRange` scales and ordering.
pub struct DecimalRangeGate<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
>;

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32> Sealed
    for DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
}

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32> Gate
    for DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    const VALID: () = {
        assert!(
            MIN_MANT.unsigned_abs() <= DECIMAL_MAX_MANTISSA
                && MAX_MANT.unsigned_abs() <= DECIMAL_MAX_MANTISSA,
            "decimal mantissa must fit in 96 bits"
        );
        let (Ok(min_s), Ok(max_s)) =
            (DecimalScale::const_try_new(MIN_SCALE), DecimalScale::const_try_new(MAX_SCALE))
        else {
            panic!("decimal scale must be <= 28");
        };
        assert!(decimal_le(MIN_MANT, min_s, MAX_MANT, max_s), "decimal range requires MIN <= MAX");
    };
}

/// Returns `true` iff `s` is a canonical non-negative-zero `Decimal` spelling:
/// optional `'-'`, a canonical non-negative integer part (`"0"` or
/// `[1-9][0-9]*`), and an optional `'.'` followed by one or more ASCII digits,
/// rejecting negative zero (`"-0"`, `"-0.0"`, `"-0.00"`), leading `'+'`,
/// leading zeros (`"00.5"`), missing integer/fractional digits (`".5"`, `"5."`),
/// and scientific notation (`"5e-1"`), while preserving positive trailing-zero
/// fractional scales (`"0.50"`, `"0.00"`).
#[must_use]
pub fn is_canonical_decimal_str(s: &str) -> bool {
    let (negative, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (int_part, frac_ok, frac_nonzero) = match body.split_once('.') {
        Some((int_part, frac_part)) => {
            let bytes = frac_part.as_bytes();
            let ok = !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit);
            let nonzero = bytes.iter().any(|&b| b != b'0');
            (int_part, ok, nonzero)
        }
        None => (body, true, false),
    };
    let int_ok = crate::primitive::numeric::is_canonical_unsigned_int_str(int_part);
    let non_neg_zero = !negative || int_part != "0" || frac_nonzero;
    int_ok && frac_ok && non_neg_zero
}

impl CanonicalFromStr for Decimal {
    #[inline]
    fn canonical_from_str(s: &str) -> Result<Self, Self::Err> {
        if !is_canonical_decimal_str(s) {
            return <Self as core::str::FromStr>::from_str("!");
        }
        let parsed = <Self as core::str::FromStr>::from_str(s)?;
        if parsed.is_zero() && s.starts_with('-') {
            return <Self as core::str::FromStr>::from_str("!");
        }
        Ok(parsed)
    }
}

/// Error returned by [`DecimalInRange`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecimalRangeError {
    /// Value was negative zero (`-0`, `-0.00`, etc.).
    IsNegZero,
    /// Value fell below the allowed inclusive minimum.
    BelowMin {
        /// Rejected value.
        value: Decimal,
    },
    /// Value exceeded the allowed inclusive maximum.
    AboveMax {
        /// Rejected value.
        value: Decimal,
    },
}

impl Display for DecimalRangeError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsNegZero => f.write_str("decimal value must not be negative zero"),
            Self::BelowMin { value } => {
                write!(f, "value {value} is below the allowed minimum")
            }
            Self::AboveMax { value } => {
                write!(f, "value {value} exceeds the allowed maximum")
            }
        }
    }
}

impl Error for DecimalRangeError {}

/// Predicate requiring `min <= decimal <= max` using exact fixed-point bounds
/// and excluding negative zero.
pub struct DecimalInRange<
    const MIN_MANT: i128,
    const MIN_SCALE: u32,
    const MAX_MANT: i128,
    const MAX_SCALE: u32,
>;

impl<const MIN_MANT: i128, const MIN_SCALE: u32, const MAX_MANT: i128, const MAX_SCALE: u32>
    Predicate<Decimal> for DecimalInRange<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>
{
    type Error = DecimalRangeError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &Decimal) -> Result<(), Self::Error> {
        force_gate::<DecimalRangeGate<MIN_MANT, MIN_SCALE, MAX_MANT, MAX_SCALE>>();
        if value.is_zero() && value.is_sign_negative() {
            return Err(DecimalRangeError::IsNegZero);
        }
        let min = Decimal::from_i128_with_scale(MIN_MANT, MIN_SCALE);
        let max = Decimal::from_i128_with_scale(MAX_MANT, MAX_SCALE);
        if *value < min {
            return Err(DecimalRangeError::BelowMin { value: *value });
        }
        if *value > max {
            return Err(DecimalRangeError::AboveMax { value: *value });
        }
        Ok(())
    }
}

/// Error returned when a [`Decimal`] is negative zero or exceeds the allowed
/// fractional scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecimalScaleError {
    /// Value was negative zero (`-0`, `-0.00`, etc.).
    IsNegZero,
    /// Value had more fractional decimal digits than allowed.
    ScaleExceedsMax {
        /// Observed normalized decimal scale (fractional digits without trailing zeros).
        actual: u32,
    },
}

impl Display for DecimalScaleError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsNegZero => f.write_str("decimal value must not be negative zero"),
            Self::ScaleExceedsMax { actual } => {
                write!(f, "decimal scale {actual} exceeds allowed maximum")
            }
        }
    }
}

impl Error for DecimalScaleError {}

/// Compile-time gate enforcing `MAX_SCALE <= 28`.
pub struct DecimalScaleGate<const MAX_SCALE: u32>;

impl<const MAX_SCALE: u32> Sealed for DecimalScaleGate<MAX_SCALE> {}

impl<const MAX_SCALE: u32> Gate for DecimalScaleGate<MAX_SCALE> {
    const VALID: () = {
        assert!(MAX_SCALE <= DECIMAL_MAX_SCALE, "decimal max_scale must be <= 28");
    };
}

/// Predicate requiring a non-negative-zero `Decimal` with
/// `value.normalize().scale() <= MAX_SCALE`.
pub struct DecimalMaxScale<const MAX_SCALE: u32>;

impl<const MAX_SCALE: u32> Predicate<Decimal> for DecimalMaxScale<MAX_SCALE> {
    type Error = DecimalScaleError;
    const __VERIN_REFINED_BOUNDARY_FLAGS: u8 =
        crate::kernel::VALUE_FLAG_NO_PROPTEST | crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    #[inline]
    fn check(value: &Decimal) -> Result<(), Self::Error> {
        force_gate::<DecimalScaleGate<MAX_SCALE>>();
        if value.is_zero() && value.is_sign_negative() {
            return Err(DecimalScaleError::IsNegZero);
        }
        let actual = value.normalize().scale();
        if actual > MAX_SCALE {
            return Err(DecimalScaleError::ScaleExceedsMax { actual });
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod force_gate {
        use super::super::{DecimalScale, decimal_range_has_scale_witness};

        #[test]
        fn compares_integer_candidates_across_signed_i64_limit() {
            crate::force_gate::<
                crate::DecimalRangeScaleGate<
                    { 10 * ((1_i128 << 63) - 1) },
                    1,
                    { 10 * (1_i128 << 63) },
                    1,
                    0,
                >,
            >();
            let one = DecimalScale::const_try_new(1).unwrap();
            let zero = DecimalScale::const_try_new(0).unwrap();
            let witness = |lo, hi| decimal_range_has_scale_witness(lo, one, hi, one, zero);
            let limit = 1_i128 << 63;
            for x in [limit - 1, limit, limit + 1] {
                assert!(witness(10 * x, 10 * x));
                assert!(witness(10 * (x - 1), 10 * x));
                assert!(!witness(10 * x - 5, 10 * x - 5));
            }
        }
    }

    mod pow10 {
        use crate::boundary::decimal::{DecimalScale, pow10};

        #[test]
        fn computes_exact_powers_of_ten_from_zero_to_max_scale() {
            assert_eq!(pow10(DecimalScale::const_try_new(0).unwrap()), 1);
            assert_eq!(pow10(DecimalScale::const_try_new(1).unwrap()), 10);
            assert_eq!(pow10(DecimalScale::const_try_new(2).unwrap()), 100);
            assert_eq!(pow10(DecimalScale::const_try_new(9).unwrap()), 1_000_000_000);
            assert_eq!(pow10(DecimalScale::const_try_new(28).unwrap()), 10_i128.pow(28));
        }
    }

    mod decimal_le {
        use crate::boundary::decimal::{DecimalScale, decimal_le};

        fn scale(s: u32) -> DecimalScale {
            DecimalScale::const_try_new(s).unwrap()
        }

        #[test]
        fn compares_same_and_cross_scale_decimals_across_all_ordering_branches() {
            // a_int < b_int
            assert!(decimal_le(1, scale(0), 2, scale(0)));
            assert!(decimal_le(99, scale(2), 1, scale(0)));
            // a_int > b_int
            assert!(!decimal_le(2, scale(0), 1, scale(0)));
            assert!(!decimal_le(1, scale(0), 99, scale(2)));
            // a_int == b_int && a_frac <= b_frac (equal and strictly less, cross-scale)
            assert!(decimal_le(1, scale(2), 10, scale(2)));
            assert!(decimal_le(15, scale(1), 150, scale(2)));
            assert!(decimal_le(150, scale(2), 15, scale(1)));
            assert!(decimal_le(100, scale(2), 1, scale(0)));
            // a_int == b_int && a_frac > b_frac
            assert!(!decimal_le(151, scale(2), 15, scale(1)));
            assert!(!decimal_le(15, scale(1), 149, scale(2)));
            assert!(!decimal_le(101, scale(2), 1, scale(0)));
            assert!(!decimal_le(5, scale(1), 1, scale(1)));
        }
    }

    mod decimal_range_has_scale_witness {
        use crate::boundary::decimal::{
            DECIMAL_MAX_MANTISSA, DecimalRangeScaleGate, DecimalScale,
            decimal_range_has_scale_witness,
        };
        use crate::kernel::force_gate;

        fn scale(s: u32) -> DecimalScale {
            DecimalScale::const_try_new(s).unwrap()
        }

        #[test]
        fn detects_inhabited_and_uninhabited_range_scale_combinations() {
            // Inverted range is always uninhabited.
            assert!(!decimal_range_has_scale_witness(2, scale(0), 1, scale(0), scale(2)));
            // Endpoint scale already within max_allowed_scale (both left and right).
            assert!(decimal_range_has_scale_witness(1, scale(2), 25, scale(3), scale(2)));
            assert!(decimal_range_has_scale_witness(1, scale(3), 2, scale(2), scale(2)));
            // Positive uninhabited range between consecutive scale-2 grid points: 0.001..=0.002.
            assert!(!decimal_range_has_scale_witness(1, scale(3), 2, scale(3), scale(2)));
            // Positive inhabited range containing 0.01: 0.001..=0.010, and exact 0.010..=0.015.
            assert!(decimal_range_has_scale_witness(1, scale(3), 10, scale(3), scale(2)));
            assert!(decimal_range_has_scale_witness(10, scale(3), 15, scale(3), scale(2)));
            // Negative uninhabited range: -0.002..=-0.001 with max_scale = 2.
            assert!(!decimal_range_has_scale_witness(-2, scale(3), -1, scale(3), scale(2)));
            // Negative inhabited range containing -0.01: -0.015..=-0.010 and -0.010..=-0.001.
            assert!(decimal_range_has_scale_witness(-15, scale(3), -10, scale(3), scale(2)));
            assert!(decimal_range_has_scale_witness(-10, scale(3), -1, scale(3), scale(2)));
            // Zero-crossing range containing 0: -0.001..=0.001 with max_scale = 0.
            assert!(decimal_range_has_scale_witness(-1, scale(3), 1, scale(3), scale(0)));
            // Full 96-bit Decimal::MAX at scale 0 with max_scale = 2.
            let max_m = i128::try_from(DECIMAL_MAX_MANTISSA).unwrap();
            assert!(decimal_range_has_scale_witness(max_m, scale(0), max_m, scale(0), scale(2)));
            // High-scale 96-bit singleton without a scale-2 witness.
            assert!(!decimal_range_has_scale_witness(max_m, scale(28), max_m, scale(28), scale(2)));

            // Compile-time gate accepts valid inhabited combinations.
            force_gate::<DecimalRangeScaleGate<1, 3, 10, 3, 2>>();
            force_gate::<DecimalRangeScaleGate<-1, 3, 1, 3, 0>>();
        }
    }

    mod canonical_from_str {
        use rust_decimal::Decimal;

        use crate::boundary::decimal::is_canonical_decimal_str;
        use crate::primitive::CanonicalFromStr;

        #[test]
        fn accepts_canonical_decimals_with_scale_and_rejects_non_canonical_text() {
            for good in ["0", "0.0", "0.00", "0.50", "5", "-5", "-0.01", "100.00"] {
                assert!(is_canonical_decimal_str(good), "expected {good:?} valid");
                assert!(Decimal::canonical_from_str(good).is_ok());
            }
            for bad in [
                "", "-", "00.5", "+0.5", ".5", "5.", "+00.50", "5e-1", "5E-1", "-0", "-0.0",
                "-0.00", "-00.5", "05", " 0.5", "0.5 ", "1_0.5",
            ] {
                assert!(!is_canonical_decimal_str(bad), "expected {bad:?} invalid");
                assert!(Decimal::canonical_from_str(bad).is_err());
            }
            assert!(Decimal::canonical_from_str("-0.00000000000000000000000000001").is_err());
            assert!(Decimal::canonical_from_str("999999999999999999999999999999999").is_err());
        }
    }

    mod decimal_range_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use rust_decimal::Decimal;

                use crate::boundary::decimal::DecimalRangeError;

                #[test]
                fn formats_all_variants() {
                    assert_eq!(
                        format!("{}", DecimalRangeError::IsNegZero),
                        "decimal value must not be negative zero"
                    );
                    assert_eq!(
                        format!("{}", DecimalRangeError::BelowMin { value: Decimal::ZERO }),
                        "value 0 is below the allowed minimum"
                    );
                    assert_eq!(
                        format!("{}", DecimalRangeError::AboveMax { value: Decimal::ONE }),
                        "value 1 exceeds the allowed maximum"
                    );
                }
            }
        }
    }

    mod decimal_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod decimal {
                    use rust_decimal::Decimal;

                    use crate::boundary::decimal::{DecimalInRange, DecimalRangeError};
                    use crate::kernel::Predicate;

                    type PriceRange = DecimalInRange<1, 2, 99_999_999, 2>;
                    type Full96BitRange = DecimalInRange<
                        -79_228_162_514_264_337_593_543_950_335,
                        0,
                        79_228_162_514_264_337_593_543_950_335,
                        0,
                    >;

                    #[test]
                    fn accepts_bounds_and_interior_and_rejects_outside_and_neg_zero() {
                        let mut neg_zero = Decimal::new(0, 2);
                        neg_zero.set_sign_negative(true);
                        assert_eq!(
                            Full96BitRange::check(&neg_zero),
                            Err(DecimalRangeError::IsNegZero)
                        );
                        assert_eq!(PriceRange::check(&neg_zero), Err(DecimalRangeError::IsNegZero));
                        assert!(Full96BitRange::check(&Decimal::ZERO).is_ok());
                        assert!(Full96BitRange::check(&Decimal::MIN).is_ok());
                        assert!(Full96BitRange::check(&Decimal::MAX).is_ok());
                        assert!(PriceRange::check(&Decimal::new(1, 2)).is_ok());
                        assert!(PriceRange::check(&Decimal::new(1_999, 2)).is_ok());
                        assert!(PriceRange::check(&Decimal::new(99_999_999, 2)).is_ok());
                        assert_eq!(
                            PriceRange::check(&Decimal::ZERO),
                            Err(DecimalRangeError::BelowMin { value: Decimal::ZERO })
                        );
                        let too_big = Decimal::new(100_000_000, 2);
                        assert_eq!(
                            PriceRange::check(&too_big),
                            Err(DecimalRangeError::AboveMax { value: too_big })
                        );
                    }
                }
            }
        }
    }

    mod decimal_scale_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use crate::boundary::decimal::DecimalScaleError;

                #[test]
                fn formats_all_variants() {
                    assert_eq!(
                        format!("{}", DecimalScaleError::IsNegZero),
                        "decimal value must not be negative zero"
                    );
                    let err = DecimalScaleError::ScaleExceedsMax { actual: 3 };
                    assert_eq!(format!("{err}"), "decimal scale 3 exceeds allowed maximum");
                }
            }
        }
    }

    mod decimal_max_scale {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod decimal {
                    use rust_decimal::Decimal;

                    use crate::boundary::decimal::{DecimalMaxScale, DecimalScaleError};
                    use crate::kernel::Predicate;

                    #[test]
                    fn accepts_scale_within_limit_and_rejects_excess_and_neg_zero() {
                        let mut neg_zero = Decimal::new(0, 3);
                        neg_zero.set_sign_negative(true);
                        let padded_one_28 = Decimal::from_i128_with_scale(10_i128.pow(28), 28);

                        assert!(DecimalMaxScale::<0>::check(&Decimal::new(1, 0)).is_ok());
                        assert!(DecimalMaxScale::<0>::check(&Decimal::new(10, 1)).is_ok());
                        assert!(DecimalMaxScale::<0>::check(&padded_one_28).is_ok());
                        assert!(DecimalMaxScale::<0>::check(&Decimal::MAX).is_ok());
                        assert!(DecimalMaxScale::<0>::check(&Decimal::MIN).is_ok());
                        assert!(DecimalMaxScale::<0>::check(&Decimal::new(0, 4)).is_ok());
                        assert_eq!(
                            DecimalMaxScale::<0>::check(&neg_zero),
                            Err(DecimalScaleError::IsNegZero)
                        );
                        assert_eq!(
                            DecimalMaxScale::<0>::check(&Decimal::new(15, 1)),
                            Err(DecimalScaleError::ScaleExceedsMax { actual: 1 })
                        );
                        assert_eq!(
                            DecimalMaxScale::<0>::check(&Decimal::new(150, 2)),
                            Err(DecimalScaleError::ScaleExceedsMax { actual: 1 })
                        );

                        assert!(DecimalMaxScale::<2>::check(&Decimal::new(19, 0)).is_ok());
                        assert!(DecimalMaxScale::<2>::check(&Decimal::new(1_999, 2)).is_ok());
                        assert!(DecimalMaxScale::<2>::check(&Decimal::new(1_230, 3)).is_ok());
                        assert!(DecimalMaxScale::<2>::check(&Decimal::new(1_000, 3)).is_ok());
                        assert!(DecimalMaxScale::<2>::check(&Decimal::new(0, 4)).is_ok());
                        assert_eq!(
                            DecimalMaxScale::<2>::check(&neg_zero),
                            Err(DecimalScaleError::IsNegZero)
                        );
                        assert_eq!(
                            DecimalMaxScale::<2>::check(&Decimal::new(19_995, 3)),
                            Err(DecimalScaleError::ScaleExceedsMax { actual: 3 })
                        );
                        assert_eq!(
                            DecimalMaxScale::<2>::check(&Decimal::new(12_340, 4)),
                            Err(DecimalScaleError::ScaleExceedsMax { actual: 3 })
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
    mod force_gate {
        use super::super::{DecimalScale, decimal_range_has_scale_witness};

        #[test]
        fn matches_integer_enumeration_near_signed_i64_limit() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(-20_i128..=10, 0_i128..=10), |(offset, width)| {
                let limit = 1_i128 << 63;
                let lo = 10 * limit + offset;
                let hi = lo + width;
                let one = DecimalScale::const_try_new(1).unwrap();
                let zero = DecimalScale::const_try_new(0).unwrap();
                let expected = (limit - 2..=limit + 2).any(|n| (lo..=hi).contains(&(10 * n)));
                assert_eq!(decimal_range_has_scale_witness(lo, one, hi, one, zero), expected);
                Ok(())
            })
            .unwrap();
        }
    }

    mod pow10 {
        use proptest::prelude::*;

        use crate::boundary::decimal::{DecimalScale, pow10};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_checked_i128_pow_including_zero(exp in any::<DecimalScale>()) {
                prop_assert_eq!(pow10(DecimalScale::const_try_new(0).unwrap()), 1);
                prop_assert_eq!(pow10(exp), 10_i128.pow(*exp.as_inner()));
            }
        }
    }

    mod decimal_le {
        use proptest::prelude::*;
        use rust_decimal::Decimal;

        use crate::boundary::decimal::{DECIMAL_MAX_SCALE, DecimalScale, decimal_le};
        use crate::kernel::Refined;
        use crate::primitive::numeric::AtMost;

        fn scale(s: u32) -> DecimalScale {
            DecimalScale::const_try_new(s).unwrap()
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn agrees_with_rust_decimal_ordering_across_all_branches(
                a_mant in -1_000_000_i64..=1_000_000_i64,
                b_mant in -1_000_000_i64..=1_000_000_i64,
                a_scale in any::<Refined<u32, AtMost<6>>>(),
                b_scale in any::<Refined<u32, AtMost<6>>>(),
                base in 0_i64..=10_000_i64,
            ) {
                let da = Decimal::new(a_mant, *a_scale.as_inner());
                let db = Decimal::new(b_mant, *b_scale.as_inner());
                prop_assert_eq!(
                    decimal_le(
                        i128::from(a_mant),
                        a_scale.weaken(),
                        i128::from(b_mant),
                        b_scale.weaken(),
                    ),
                    da <= db
                );
                // Deterministically hit all four comparison branches every case:
                let base128 = i128::from(base);
                prop_assert!(decimal_le(base128, scale(0), base128 + 1, scale(0)));
                prop_assert!(!decimal_le(base128 + 1, scale(0), base128, scale(0)));
                prop_assert!(decimal_le(base128 * 10 + 5, scale(1), base128 * 100 + 50, scale(2)));
                prop_assert!(!decimal_le(base128 * 100 + 51, scale(2), base128 * 10 + 5, scale(1)));
                prop_assert!(decimal_le(0, scale(DECIMAL_MAX_SCALE), 0, scale(0)));
            }
        }
    }

    mod decimal_range_has_scale_witness {
        use proptest::prelude::*;
        use rust_decimal::Decimal;

        use crate::boundary::decimal::{DecimalScale, decimal_range_has_scale_witness};
        use crate::kernel::Refined;
        use crate::primitive::numeric::AtMost;

        fn scale(s: u32) -> DecimalScale {
            DecimalScale::const_try_new(s).unwrap()
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn agrees_with_brute_force_grid_search_over_bounded_ranges(
                min_m in -500_i64..=500_i64,
                max_m in -500_i64..=500_i64,
                min_s in any::<Refined<u32, AtMost<3>>>(),
                max_s in any::<Refined<u32, AtMost<3>>>(),
                allowed in any::<Refined<u32, AtMost<2>>>(),
            ) {
                let min_s_raw = *min_s.as_inner();
                let max_s_raw = *max_s.as_inner();
                let allowed_raw = *allowed.as_inner();
                let d_min = Decimal::new(min_m, min_s_raw);
                let d_max = Decimal::new(max_m, max_s_raw);
                let min_scale: DecimalScale = min_s.weaken();
                let max_scale: DecimalScale = max_s.weaken();
                let allowed_scale: DecimalScale = allowed.weaken();
                let got = decimal_range_has_scale_witness(
                    i128::from(min_m),
                    min_scale,
                    i128::from(max_m),
                    max_scale,
                    allowed_scale,
                );
                let expected = if d_min <= d_max {
                    // Brute-force check over all grid points k / 10^allowed in [-50_000, 50_000]:
                    let mut found = false;
                    let scale_factor = 10_i64.pow(allowed_raw);
                    let lo_k = (min_m / 10_i64.pow(min_s_raw)).saturating_sub(1) * scale_factor;
                    let hi_k = (max_m / 10_i64.pow(max_s_raw)).saturating_add(1) * scale_factor;
                    for k in lo_k..=hi_k {
                        let candidate = Decimal::new(k, allowed_raw);
                        if candidate >= d_min && candidate <= d_max {
                            found = true;
                            break;
                        }
                    }
                    found
                } else {
                    false
                };
                prop_assert_eq!(got, expected);

                // High-magnitude 96-bit grid boundary checks (max_q / min_q clamping):
                let max96 = i128::try_from(crate::boundary::decimal::DECIMAL_MAX_MANTISSA).unwrap();
                prop_assert!(decimal_range_has_scale_witness(
                    max96,
                    scale(0),
                    max96,
                    scale(0),
                    scale(0),
                ));
                prop_assert!(decimal_range_has_scale_witness(
                    max96,
                    scale(0),
                    max96,
                    scale(0),
                    scale(1),
                ));
                prop_assert!(!decimal_range_has_scale_witness(
                    max96,
                    scale(1),
                    max96,
                    scale(1),
                    scale(0),
                ));
                prop_assert!(decimal_range_has_scale_witness(
                    -max96,
                    scale(0),
                    -max96,
                    scale(0),
                    scale(1),
                ));
                prop_assert!(!decimal_range_has_scale_witness(
                    -max96,
                    scale(1),
                    -max96,
                    scale(1),
                    scale(0),
                ));

                // Deterministically hit all branches every case:
                prop_assert!(!decimal_range_has_scale_witness(2, scale(0), 1, scale(0), scale(2)));
                prop_assert!(decimal_range_has_scale_witness(1, scale(2), 25, scale(3), scale(2)));
                prop_assert!(decimal_range_has_scale_witness(1, scale(3), 2, scale(2), scale(2)));
                prop_assert!(!decimal_range_has_scale_witness(1, scale(3), 2, scale(3), scale(2)));
                prop_assert!(decimal_range_has_scale_witness(1, scale(3), 10, scale(3), scale(2)));
                prop_assert!(!decimal_range_has_scale_witness(-2, scale(3), -1, scale(3), scale(2)));
                prop_assert!(decimal_range_has_scale_witness(-10, scale(3), -1, scale(3), scale(2)));
            }
        }
    }

    mod canonical_from_str {
        use alloc::format;

        use proptest::prelude::*;
        use rust_decimal::Decimal;

        use crate::boundary::decimal::is_canonical_decimal_str;
        use crate::primitive::CanonicalFromStr;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 64,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn round_trips_display_for_non_negative_zero_decimals(
                mant in -1_000_000_i64..=1_000_000_i64,
                scale in 0_u32..=6_u32,
            ) {
                let d = Decimal::new(mant, scale);
                let text = format!("{d}");
                prop_assert!(is_canonical_decimal_str(&text));
                let parsed = Decimal::canonical_from_str(&text).unwrap();
                prop_assert_eq!(parsed, d);
                prop_assert_eq!(parsed.scale(), d.scale());
                let plus = format!("+{text}");
                let exp = format!("{text}e0");
                prop_assert!(!is_canonical_decimal_str(&plus));
                prop_assert!(!is_canonical_decimal_str(&exp));
            }
        }
    }

    mod decimal_range_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;
                use rust_decimal::Decimal;

                use crate::boundary::decimal::DecimalRangeError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn embeds_rejected_decimal_in_display_output(cents in -10_000_i64..=10_000_i64) {
                        let d = Decimal::new(cents, 2);
                        prop_assert_eq!(
                            format!("{}", DecimalRangeError::IsNegZero),
                            "decimal value must not be negative zero"
                        );
                        prop_assert_eq!(
                            format!("{}", DecimalRangeError::BelowMin { value: d }),
                            format!("value {d} is below the allowed minimum")
                        );
                        prop_assert_eq!(
                            format!("{}", DecimalRangeError::AboveMax { value: d }),
                            format!("value {d} exceeds the allowed maximum")
                        );
                    }
                }
            }
        }
    }

    mod decimal_in_range {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod decimal {
                    use proptest::prelude::*;
                    use rust_decimal::Decimal;

                    use crate::boundary::decimal::{DecimalInRange, DecimalRangeError};
                    use crate::kernel::Predicate;

                    type PriceRange = DecimalInRange<100, 2, 10_000, 2>;

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn classifies_below_inside_above_and_neg_zero_fixed_point_bounds(
                            below_cents in -10_000_i64..=99_i64,
                            in_cents in 100_i64..=10_000_i64,
                            above_cents in 10_001_i64..=100_000_i64,
                            neg_zero_scale in 0_u32..=28_u32,
                        ) {
                            let low = Decimal::new(below_cents, 2);
                            let mid = Decimal::new(in_cents, 2);
                            let high = Decimal::new(above_cents, 2);
                            let mut neg_zero = Decimal::new(0, neg_zero_scale);
                            neg_zero.set_sign_negative(true);

                            prop_assert!(PriceRange::check(&Decimal::new(100, 2)).is_ok());
                            prop_assert!(PriceRange::check(&Decimal::new(10_000, 2)).is_ok());
                            prop_assert_eq!(
                                PriceRange::check(&neg_zero),
                                Err(DecimalRangeError::IsNegZero)
                            );
                            prop_assert_eq!(
                                PriceRange::check(&low),
                                Err(DecimalRangeError::BelowMin { value: low })
                            );
                            prop_assert!(PriceRange::check(&mid).is_ok());
                            prop_assert_eq!(
                                PriceRange::check(&high),
                                Err(DecimalRangeError::AboveMax { value: high })
                            );
                        }
                    }
                }
            }
        }
    }

    mod decimal_scale_error {
        pub(super) mod display {
            pub(super) mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use crate::boundary::decimal::DecimalScaleError;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn embeds_actual_scale_in_display_output(actual in 0_u32..=100_u32) {
                        prop_assert_eq!(
                            format!("{}", DecimalScaleError::IsNegZero),
                            "decimal value must not be negative zero"
                        );
                        let rendered = format!("{}", DecimalScaleError::ScaleExceedsMax { actual });
                        prop_assert_eq!(
                            rendered,
                            format!("decimal scale {actual} exceeds allowed maximum")
                        );
                    }
                }
            }
        }
    }

    mod decimal_max_scale {
        pub(super) mod predicate {
            pub(super) mod check {
                pub(super) mod decimal {
                    use proptest::prelude::*;
                    use rust_decimal::Decimal;

                    use crate::boundary::decimal::{
                        DECIMAL_MAX_MANTISSA, DECIMAL_MAX_SCALE, DecimalMaxScale, DecimalScaleError,
                    };
                    use crate::kernel::Predicate;

                    const MAX_96: i128 = DECIMAL_MAX_MANTISSA.cast_signed();

                    fn independent_normalized_scale(mut mant: i128, mut scale: u32) -> u32 {
                        if mant == 0 {
                            return 0;
                        }
                        while scale > 0 && mant % 10 == 0 {
                            mant /= 10;
                            scale -= 1;
                        }
                        scale
                    }

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 64,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn accepts_scales_up_to_limit_and_rejects_above_and_neg_zero(
                            small_mant in -10_000_i64..=10_000_i64,
                            wide_mant in prop_oneof![
                                1 => Just(0_i128),
                                1 => Just(10_i128.pow(28)),
                                1 => Just(-10_i128.pow(28)),
                                1 => Just(MAX_96),
                                1 => Just(-MAX_96),
                                4 => -MAX_96..=MAX_96,
                            ],
                            ok_scale in 0_u32..=2_u32,
                            pad in 1_u32..=4_u32,
                            any_scale in 0_u32..=DECIMAL_MAX_SCALE,
                            bad_scale in 3_u32..=DECIMAL_MAX_SCALE,
                        ) {
                            let mut neg_zero = Decimal::new(0, any_scale);
                            neg_zero.set_sign_negative(true);
                            prop_assert_eq!(
                                DecimalMaxScale::<2>::check(&neg_zero),
                                Err(DecimalScaleError::IsNegZero)
                            );

                            let ok_val = Decimal::new(small_mant, ok_scale);
                            let padded_ok =
                                Decimal::new(small_mant * 10_i64.pow(pad), ok_scale + pad);
                            prop_assert!(
                                DecimalMaxScale::<2>::check(&Decimal::new(small_mant, 2)).is_ok()
                            );
                            prop_assert!(DecimalMaxScale::<2>::check(&ok_val).is_ok());
                            prop_assert!(DecimalMaxScale::<2>::check(&padded_ok).is_ok());
                            prop_assert!(
                                DecimalMaxScale::<0>::check(&Decimal::from_i128_with_scale(
                                    10_i128.pow(28),
                                    28
                                ))
                                .is_ok()
                            );

                            let arbitrary = Decimal::from_i128_with_scale(wide_mant, any_scale);
                            let expected_scale = independent_normalized_scale(wide_mant, any_scale);
                            let expected = if expected_scale > 2 {
                                Err(DecimalScaleError::ScaleExceedsMax { actual: expected_scale })
                            } else {
                                Ok(())
                            };
                            prop_assert_eq!(DecimalMaxScale::<2>::check(&arbitrary), expected);

                            // A mantissa not divisible by 10 has exact normalized scale `bad_scale`.
                            let non_zero_tail =
                                if small_mant % 10 == 0 { small_mant + 1 } else { small_mant };
                            let bad_val = Decimal::new(non_zero_tail, bad_scale);
                            prop_assert_eq!(
                                DecimalMaxScale::<2>::check(&bad_val),
                                Err(DecimalScaleError::ScaleExceedsMax { actual: bad_scale })
                            );
                            if bad_scale < DECIMAL_MAX_SCALE {
                                let padded_bad = Decimal::new(non_zero_tail * 10, bad_scale + 1);
                                prop_assert_eq!(
                                    DecimalMaxScale::<2>::check(&padded_bad),
                                    Err(DecimalScaleError::ScaleExceedsMax { actual: bad_scale })
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

//! Quarantined foreign-carrier clause parsing and codegen for `#[verin::domain]`:
//! binary floats (`f32`/`f64`), fixed-point decimals (`Decimal`), and hardened
//! HTTP/HTTPS URLs (`url::Url`).

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{
    Attribute, Expr, ExprLit, ExprRange, ExprUnary, Ident, Lit, LitInt, RangeLimits, Token, Type,
    UnOp, Visibility,
};

use crate::bounds::OrderedRange;
use crate::schema_emit::{
    emit_date_arbitrary, emit_date_json_schema, emit_decimal_arbitrary, emit_decimal_json_schema,
    emit_float_finite_arbitrary, emit_float_json_schema, emit_float_or_decimal_arbitrary,
    emit_float_or_decimal_json_schema, emit_float_range_arbitrary, emit_http_url_arbitrary,
    emit_http_url_json_schema, emit_int_or_decimal_arbitrary, emit_int_or_decimal_json_schema,
    emit_uuid_arbitrary, emit_uuid_json_schema,
};
use crate::serde_emit::{
    emit_date_serde, emit_decimal_serde, emit_delegated_wire_injective, emit_refined_serde,
    emit_url_serde, emit_uuid_serde, emit_wire_injective,
};

pub(crate) type NaiveDateCeDays = verin_core::Refined<
    i32,
    verin_core::Within<
        { verin_core::NAIVE_DATE_MIN_CE_DAYS as i128 },
        { verin_core::NAIVE_DATE_MAX_CE_DAYS as i128 },
    >,
>;

/// Parsed `chrono::NaiveDate` range constraint shared between `#[verin::model]`
/// and `#[verin::domain]`.
#[derive(Clone, Copy)]
pub(crate) enum DateRangeConstraint {
    InRange(OrderedRange<NaiveDateCeDays>),
    AtLeast(NaiveDateCeDays),
    AtMost(NaiveDateCeDays),
}

impl DateRangeConstraint {
    /// Return inclusive `(min_ce_days, max_ce_days)` bounds for strategy sampling.
    pub(crate) const fn bounds_ce_days(self) -> (i32, i32) {
        match self {
            Self::InRange(range) => (*range.min().as_inner(), *range.max().as_inner()),
            Self::AtLeast(min) => (*min.as_inner(), verin_core::NAIVE_DATE_MAX_CE_DAYS),
            Self::AtMost(max) => (verin_core::NAIVE_DATE_MIN_CE_DAYS, *max.as_inner()),
        }
    }

    /// Emit `Value::__VERIN_MAX_CARDINALITY` for genuinely two-sided date ranges.
    ///
    /// One-sided bounds (`AtLeast` / `AtMost`) stay at the default `None` because
    /// `chrono::NaiveDate` can represent out-of-range sentinel dates outside
    /// `NaiveDate::MIN..=NaiveDate::MAX` via timezone conversion.
    pub(crate) fn max_cardinality_tokens(self) -> TokenStream {
        match self {
            Self::InRange(range) => {
                let count =
                    u128::from(range.max().as_inner().abs_diff(*range.min().as_inner())) + 1;
                quote! {
                    const __VERIN_MAX_CARDINALITY: ::core::option::Option<::core::primitive::u128> =
                        ::core::option::Option::Some(#count);
                }
            }
            Self::AtLeast(_) | Self::AtMost(_) => TokenStream::new(),
        }
    }

    /// Emit the `schemars` helper expression for this date range constraint.
    pub(crate) fn schema_expr(self) -> TokenStream {
        match self {
            Self::InRange(range) if range.min() == range.max() => {
                let ce_days = *range.min().as_inner();
                quote! { ::verin::__private::singleton_date_field_schemars(#ce_days) }
            }
            Self::AtLeast(min) if *min.as_inner() == verin_core::NAIVE_DATE_MAX_CE_DAYS => {
                let ce_days = *min.as_inner();
                quote! { ::verin::__private::singleton_date_field_schemars(#ce_days) }
            }
            Self::AtMost(max) if *max.as_inner() == verin_core::NAIVE_DATE_MIN_CE_DAYS => {
                let ce_days = *max.as_inner();
                quote! { ::verin::__private::singleton_date_field_schemars(#ce_days) }
            }
            Self::InRange(range)
                if *range.min().as_inner() >= -365 && *range.max().as_inner() <= 3_652_059 =>
            {
                quote! { ::verin::__private::date_field_schemars() }
            }
            _ => quote! { ::verin::__private::extended_date_field_schemars() },
        }
    }
}

fn looks_like_date_literal(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    let _ = fork.parse::<Token![-]>().is_ok() || fork.parse::<Token![+]>().is_ok();
    fork.parse::<LitInt>().is_ok()
        && fork.parse::<Token![-]>().is_ok()
        && fork.parse::<LitInt>().is_ok()
}

/// Returns `true` when the next tokens begin a Gregorian date range
/// (`YYYY-MM-DD..=YYYY-MM-DD`, `YYYY-MM-DD..`, or `..=YYYY-MM-DD`).
pub(crate) fn looks_like_date_range(input: ParseStream<'_>) -> bool {
    if looks_like_date_literal(input) {
        return true;
    }
    let fork = input.fork();
    fork.parse::<Token![..=]>().is_ok() && looks_like_date_literal(&fork)
}

const fn is_valid_gregorian_ymd(year: i32, month: u32, day: u32) -> bool {
    if day < 1 {
        return false;
    }
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return false,
    };
    day <= max_day
}

fn format_iso_ymd(year: i32, month: u32, day: u32) -> String {
    if year < 0 {
        format!("-{:04}-{month:02}-{day:02}", year.unsigned_abs())
    } else if year > 9999 {
        format!("+{year:05}-{month:02}-{day:02}")
    } else {
        format!("{year:04}-{month:02}-{day:02}")
    }
}

fn parse_date_literal(input: ParseStream<'_>) -> syn::Result<(NaiveDateCeDays, Span)> {
    let negative = input.parse::<Token![-]>().is_ok();
    if !negative {
        drop(input.parse::<Token![+]>());
    }
    let year_lit: LitInt = input.parse()?;
    crate::reject_lit_suffix(year_lit.suffix(), year_lit.span(), "date literal")?;
    let span = year_lit.span();
    let year: i32 = if negative {
        format!("-{}", year_lit.base10_digits())
            .parse::<i32>()
            .map_err(|err| syn::Error::new(span, format!("invalid date year: {err}")))?
    } else {
        year_lit.base10_parse()?
    };
    let _: Token![-] = input.parse()?;
    let month_lit: LitInt = input.parse()?;
    crate::reject_lit_suffix(month_lit.suffix(), month_lit.span(), "date literal")?;
    let month: u32 = month_lit.base10_parse()?;
    let _: Token![-] = input.parse()?;
    let day_lit: LitInt = input.parse()?;
    crate::reject_lit_suffix(day_lit.suffix(), day_lit.span(), "date literal")?;
    let day: u32 = day_lit.base10_parse()?;
    if !is_valid_gregorian_ymd(year, month, day) {
        // Every `i32` year is valid in Gregorian calendar validation, so point at the month or day.
        let invalid = if (1..=12).contains(&month) { &day_lit } else { &month_lit };
        let rendered = format_iso_ymd(year, month, day);
        return Err(syn::Error::new(
            invalid.span(),
            format!("invalid Gregorian date `{rendered}`"),
        ));
    }
    let refined_days = verin_core::ymd_to_ce_days(year, month, day)
        .and_then(|days| NaiveDateCeDays::const_try_new(days).ok())
        .ok_or_else(|| {
            let rendered = format_iso_ymd(year, month, day);
            syn::Error::new(span, format!("date `{rendered}` is outside chrono::NaiveDate range"))
        })?;
    Ok((refined_days, span))
}

/// Parse a Gregorian date range (`lo..=hi`, `lo..`, or `..=hi`), auto-canonicalizing
/// endpoints pinned at `NaiveDate::MIN` or `NaiveDate::MAX` to one-sided bounds.
pub(crate) fn parse_date_range(input: ParseStream<'_>) -> syn::Result<DateRangeConstraint> {
    if input.parse::<Token![..=]>().is_ok() {
        let (max_days, _) = parse_date_literal(input)?;
        return Ok(DateRangeConstraint::AtMost(max_days));
    }
    let (min_days, span) = parse_date_literal(input)?;
    if input.parse::<Token![..=]>().is_ok() {
        let (max_days, _) = parse_date_literal(input)?;
        let ordered = OrderedRange::try_new(min_days, max_days).ok_or_else(|| {
            syn::Error::new(span, "date range minimum must be less than or equal to maximum")
        })?;
        if *min_days.as_inner() == verin_core::NAIVE_DATE_MIN_CE_DAYS
            && *max_days.as_inner() < verin_core::NAIVE_DATE_MAX_CE_DAYS
        {
            Ok(DateRangeConstraint::AtMost(max_days))
        } else if *max_days.as_inner() == verin_core::NAIVE_DATE_MAX_CE_DAYS
            && *min_days.as_inner() > verin_core::NAIVE_DATE_MIN_CE_DAYS
        {
            Ok(DateRangeConstraint::AtLeast(min_days))
        } else {
            Ok(DateRangeConstraint::InRange(ordered))
        }
    } else if input.parse::<Token![..]>().is_ok() {
        if !input.is_empty() && !input.peek(Token![,]) {
            return Err(
                input.error("use inclusive `..=` date ranges like `2025-01-01..=2035-12-31`")
            );
        }
        Ok(DateRangeConstraint::AtLeast(min_days))
    } else {
        Err(input.error("expected `..=` or `..` after date literal"))
    }
}

/// Valid RFC 9562 UUID version numbers supported by `#[verin::domain(uuid_v*)]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Rfc9562Version {
    V1 = 1,
    V3 = 3,
    V4 = 4,
    V5 = 5,
    V6 = 6,
    V7 = 7,
    V8 = 8,
}

impl Rfc9562Version {
    /// All seven RFC 9562 versions supported by `verin`.
    #[cfg(test)]
    pub const ALL: [Self; 7] =
        [Self::V1, Self::V3, Self::V4, Self::V5, Self::V6, Self::V7, Self::V8];

    /// Parse a `#[verin::domain(...)]` clause identifier into an RFC 9562 version.
    pub fn from_clause(clause: &str) -> Option<Self> {
        match clause {
            "uuid_v1" => Some(Self::V1),
            "uuid_v3" => Some(Self::V3),
            "uuid_v4" => Some(Self::V4),
            "uuid_v5" => Some(Self::V5),
            "uuid_v6" => Some(Self::V6),
            "uuid_v7" => Some(Self::V7),
            "uuid_v8" => Some(Self::V8),
            _ => None,
        }
    }

    /// Return the numeric RFC 9562 version nibble (`1, 3, 4, 5, 6, 7, 8`).
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

#[cfg(test)]
impl proptest::arbitrary::Arbitrary for Rfc9562Version {
    type Parameters = ();
    type Strategy = proptest::strategy::BoxedStrategy<Self>;

    fn arbitrary_with(_args: Self::Parameters) -> Self::Strategy {
        use proptest::strategy::Strategy;
        proptest::sample::select(Self::ALL.to_vec()).boxed()
    }
}

/// Fractional decimal scale proven `<= 28` (`DECIMAL_MAX_SCALE`).
pub type DecimalScale =
    verin_core::Refined<u32, verin_core::AtMost<{ verin_core::DECIMAL_MAX_SCALE as i128 }>>;

/// Zero fractional scale (`0 <= 28`), proven at compile time.
pub const DECIMAL_SCALE_ZERO: DecimalScale = match DecimalScale::const_try_new(0) {
    Ok(v) => v,
    Err(_) => panic!("0 <= DECIMAL_MAX_SCALE"),
};

/// Standard Rust primitive floating-point literal suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatSuffix {
    F32,
    F64,
}

impl FloatSuffix {
    /// Parse a standard Rust float literal suffix (`"f32"` or `"f64"`).
    pub fn parse(suffix: &str) -> Option<Self> {
        match suffix {
            "f32" => Some(Self::F32),
            "f64" => Some(Self::F64),
            _ => None,
        }
    }

    /// Return the canonical primitive float suffix text.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }

    /// Return the primitive float type identifier positioned at `span`.
    pub fn ident(self, span: Span) -> Ident {
        Ident::new(self.as_str(), span)
    }
}

/// Exact base-10 decimal literal `(mantissa, scale)` parsed from a float or
/// integer literal token.
#[derive(Clone, Copy)]
pub struct DecimalLit {
    pub mantissa: i128,
    pub scale: DecimalScale,
    pub suffix: Option<FloatSuffix>,
    pub span: proc_macro2::Span,
}

/// Float/decimal range, `chrono::NaiveDate` range, `http_url`, or RFC 9562
/// `uuid_v*` specification parsed from `#[verin::domain]`.
pub enum BoundaryDomainArgs {
    DateRange(DateRangeConstraint),
    DecimalRange { min: DecimalLit, max: DecimalLit, max_scale: Option<DecimalScale> },
    DecimalScaleOnly(DecimalScale),
    Finite,
    HttpUrl,
    UuidVersion(Rfc9562Version),
}

fn is_float_lit_atom(expr: &Expr) -> bool {
    match crate::peel_expr_group(expr) {
        Expr::Lit(ExprLit { lit: Lit::Float(_), .. }) => true,
        Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) => crate::is_rust_float_suffix(lit.suffix()),
        _ => false,
    }
}

fn is_float_lit_expr(expr: &Expr) -> bool {
    match crate::peel_expr_group(expr) {
        Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr: inner, .. }) => is_float_lit_atom(inner),
        other => is_float_lit_atom(other),
    }
}

/// Returns `true` when either endpoint of a range expression is a float literal
/// (e.g. `0.0..=1.0` or `0.01..=999_999.99`).
pub fn looks_like_float_or_decimal_range(range: &ExprRange) -> bool {
    range.start.as_deref().is_some_and(is_float_lit_expr)
        || range.end.as_deref().is_some_and(is_float_lit_expr)
}

fn parse_decimal_lit_str(
    raw: &str,
    negative: bool,
    suffix: Option<FloatSuffix>,
    span: proc_macro2::Span,
) -> syn::Result<DecimalLit> {
    let cleaned: String = raw.chars().filter(|&c| c != '_').collect();
    if cleaned.contains(['e', 'E']) {
        return Err(syn::Error::new(
            span,
            "scientific notation is not supported in `#[verin::domain]` bounds; use decimal digits",
        ));
    }
    let (int_part, raw_frac) = match cleaned.split_once('.') {
        Some((i, f)) => (i, f),
        None => (cleaned.as_str(), ""),
    };
    let build = |frac_part: &str| -> syn::Result<DecimalLit> {
        let scale = u32::try_from(frac_part.len())
            .ok()
            .and_then(|n| DecimalScale::try_new(n).ok())
            .ok_or_else(|| {
                syn::Error::new(span, "decimal bound supports at most 28 fractional digits")
            })?;
        let combined = if negative {
            format!("-{int_part}{frac_part}")
        } else {
            format!("{int_part}{frac_part}")
        };
        let mantissa = combined.parse::<i128>().map_err(|err| {
            syn::Error::new(span, format!("invalid decimal literal bound: {err}"))
        })?;
        Ok(DecimalLit { mantissa, scale, suffix, span })
    };
    match build(raw_frac) {
        Ok(lit) if lit.mantissa.unsigned_abs() <= verin_core::DECIMAL_MAX_MANTISSA => Ok(lit),
        _ => build(raw_frac.trim_end_matches('0')),
    }
}

fn parse_decimal_int_suffix(
    suffix: &str,
    span: proc_macro2::Span,
) -> syn::Result<Option<FloatSuffix>> {
    if let Some(float_suffix) = FloatSuffix::parse(suffix) {
        Ok(Some(float_suffix))
    } else if suffix.is_empty() {
        Ok(None)
    } else {
        crate::reject_non_rust_int_suffix(suffix, span, "float/decimal bound")?;
        Err(syn::Error::new(
            span,
            format!("integer literal suffix `{suffix}` cannot be used in float/decimal bound"),
        ))
    }
}

fn parse_decimal_expr(expr: &Expr) -> syn::Result<DecimalLit> {
    match crate::peel_expr_group(expr) {
        Expr::Lit(ExprLit { lit: Lit::Float(lit), .. }) => {
            crate::reject_non_rust_float_suffix(lit.suffix(), lit.span(), "float/decimal bound")?;
            parse_decimal_lit_str(
                lit.base10_digits(),
                false,
                FloatSuffix::parse(lit.suffix()),
                lit.span(),
            )
        }
        Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) => {
            let suffix = parse_decimal_int_suffix(lit.suffix(), lit.span())?;
            parse_decimal_lit_str(lit.base10_digits(), false, suffix, lit.span())
        }
        Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr: inner, .. }) => {
            match crate::peel_expr_group(inner) {
                Expr::Lit(ExprLit { lit: Lit::Float(lit), .. }) => {
                    crate::reject_non_rust_float_suffix(
                        lit.suffix(),
                        lit.span(),
                        "float/decimal bound",
                    )?;
                    parse_decimal_lit_str(
                        lit.base10_digits(),
                        true,
                        FloatSuffix::parse(lit.suffix()),
                        lit.span(),
                    )
                }
                Expr::Lit(ExprLit { lit: Lit::Int(lit), .. }) => {
                    let suffix = parse_decimal_int_suffix(lit.suffix(), lit.span())?;
                    parse_decimal_lit_str(lit.base10_digits(), true, suffix, lit.span())
                }
                _ => Err(syn::Error::new(expr.span(), "expected a numeric bound literal")),
            }
        }
        _ => Err(syn::Error::new(expr.span(), "expected a numeric bound literal")),
    }
}

/// Parse an inclusive float/decimal range (`MIN..=MAX`).
pub fn parse_decimal_or_float_range(range: &ExprRange) -> syn::Result<(DecimalLit, DecimalLit)> {
    match (&range.start, &range.limits, &range.end) {
        (Some(start), RangeLimits::Closed(_), Some(end)) => {
            Ok((parse_decimal_expr(start)?, parse_decimal_expr(end)?))
        }
        _ => Err(syn::Error::new(
            range.span(),
            "float/decimal `#[verin::domain]` bounds require a closed inclusive range `MIN..=MAX`",
        )),
    }
}

impl DecimalLit {
    fn cmp_value(self, other: Self) -> core::cmp::Ordering {
        let d1 = 10_i128.pow(*self.scale.as_inner());
        let d2 = 10_i128.pow(*other.scale.as_inner());
        let q1 = self.mantissa.div_euclid(d1);
        let q2 = other.mantissa.div_euclid(d2);
        q1.cmp(&q2).then_with(|| {
            let r1 = self.mantissa.rem_euclid(d1);
            let r2 = other.mantissa.rem_euclid(d2);
            let s1 = *self.scale.as_inner();
            let s2 = *other.scale.as_inner();
            match s1.cmp(&s2) {
                core::cmp::Ordering::Less => (r1 * 10_i128.pow(s2 - s1)).cmp(&r2),
                core::cmp::Ordering::Equal => r1.cmp(&r2),
                core::cmp::Ordering::Greater => r1.cmp(&(r2 * 10_i128.pow(s1 - s2))),
            }
        })
    }
}

/// Returns whether `ty` is spelled as `f32` or `f64` (including `core::primitive::f64`).
pub fn is_binary_float_type(ty: &Type) -> bool {
    crate::verus_emit::extract_primitive_ident(ty)
        .is_some_and(|id| matches!(crate::unraw_ident(id).as_str(), "f32" | "f64"))
}

/// Returns whether `ty` is written as a path rooted at `rust_decimal` ending in `Decimal`.
pub fn is_qualified_decimal_type(ty: &Type) -> bool {
    let Type::Path(tp) = crate::peel_type_wrappers(ty) else {
        return false;
    };
    let names: Vec<_> = tp.path.segments.iter().map(|seg| crate::unraw_ident(&seg.ident)).collect();
    tp.qself.is_none()
        && names.len() > 1
        && names[0] == "rust_decimal"
        && names.last().is_some_and(|last| last == "Decimal")
}

/// Returns whether `ty` is written as the bare single-segment identifier `Decimal`.
pub fn is_bare_decimal_type(ty: &Type) -> bool {
    let Type::Path(tp) = crate::peel_type_wrappers(ty) else {
        return false;
    };
    let names: Vec<_> = tp.path.segments.iter().map(|seg| crate::unraw_ident(&seg.ident)).collect();
    tp.qself.is_none() && names.len() == 1 && names[0] == "Decimal"
}

fn decimal_to_rational(lit: DecimalLit) -> syn::Result<(i64, u64)> {
    verin_core::reduce_decimal_to_rational(lit.mantissa, lit.scale).map_err(|err| match err {
        verin_core::DecimalRationalError::NumeratorOverflow => {
            syn::Error::new(lit.span, "float bound numerator exceeds `i64`")
        }
        verin_core::DecimalRationalError::DenominatorOverflow => {
            syn::Error::new(lit.span, "float bound denominator exceeds `u64`")
        }
    })
}

#[cfg(test)]
pub fn expand_boundary_domain(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    args: &BoundaryDomainArgs,
    no_proptest: bool,
) -> syn::Result<TokenStream> {
    let emit = crate::EmitControls {
        proptest: if no_proptest {
            crate::ProptestControl::Never
        } else {
            crate::ProptestControl::Default
        },
        ..crate::EmitControls::default()
    };
    expand_boundary_domain_with_emit(vis, name, attrs, inner_ty, args, &emit)
}

fn emit_float_suffix_guard(
    suffix: FloatSuffix,
    span: proc_macro2::Span,
    inner_ty: &Type,
) -> TokenStream {
    let suffix_ident = suffix.ident(span);
    quote! {
        const _: () = ::verin::__private::assert_float_suffix_carrier::<
            #inner_ty,
            ::core::primitive::#suffix_ident,
        >();
    }
}

#[derive(Clone, Copy)]
struct BoundaryHeader<'a> {
    vis: &'a Visibility,
    name: &'a Ident,
    attrs: &'a [Attribute],
    inner_ty: &'a Type,
    err_name: &'a Ident,
}

#[allow(clippy::too_many_lines)]
pub fn expand_boundary_domain_with_emit(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    args: &BoundaryDomainArgs,
    emit: &crate::EmitControls,
) -> syn::Result<TokenStream> {
    let err_name = format_ident!("{}Error", crate::unraw_ident(name));
    let header = BoundaryHeader { vis, name, attrs, inner_ty, err_name: &err_name };

    let allow_dep = crate::domain_allow(attrs);
    let mut suffix_guards = TokenStream::new();
    let (body, arb_impl) = match args {
        BoundaryDomainArgs::DateRange(constraint) => {
            let (min_days, max_days) = constraint.bounds_ce_days();
            (
                expand_date_range(header, *constraint, emit),
                emit_date_arbitrary(name, min_days, max_days),
            )
        }
        BoundaryDomainArgs::Finite => {
            (expand_float_finite(header, emit), emit_float_finite_arbitrary(name))
        }
        BoundaryDomainArgs::HttpUrl => {
            (expand_http_url(header, emit), emit_http_url_arbitrary(name))
        }
        BoundaryDomainArgs::UuidVersion(version) => {
            (expand_uuid_version(header, *version, emit), emit_uuid_arbitrary(name, *version))
        }
        BoundaryDomainArgs::DecimalScaleOnly(ms) => {
            if is_binary_float_type(inner_ty) {
                return Err(syn::Error::new(
                    name.span(),
                    "`max_scale` is only valid for `Decimal` domain types, not binary floats",
                ));
            }
            let max_96 = (1_i128 << 96) - 1;
            (
                expand_decimal(header, DecimalSpec::ScaleOnly(*ms), emit),
                emit_decimal_arbitrary(name, -max_96, 0, max_96, 0, *ms.as_inner()),
            )
        }
        BoundaryDomainArgs::DecimalRange { min, max, max_scale } => {
            if let (Some(lo_s), Some(hi_s)) = (min.suffix, max.suffix)
                && lo_s != hi_s
            {
                return Err(syn::Error::new(
                    max.span,
                    format!(
                        "conflicting float bound suffixes `{}` and `{}`",
                        lo_s.as_str(),
                        hi_s.as_str(),
                    ),
                ));
            }
            for bound in [min, max] {
                if let Some(suffix) = bound.suffix {
                    suffix_guards.extend(emit_float_suffix_guard(suffix, bound.span, inner_ty));
                }
            }
            if is_binary_float_type(inner_ty) {
                if max_scale.is_some() {
                    return Err(syn::Error::new(
                        name.span(),
                        "`max_scale` is only valid for `Decimal` domain types, not binary floats",
                    ));
                }
                let (min_num, min_den) = decimal_to_rational(*min)?;
                let (max_num, max_den) = decimal_to_rational(*max)?;
                if i128::from(min_num) * i128::from(max_den)
                    > i128::from(max_num) * i128::from(min_den)
                {
                    return Err(syn::Error::new(
                        name.span(),
                        "float range minimum must be <= maximum",
                    ));
                }
                (
                    expand_float_range(header, (min_num, min_den), (max_num, max_den), emit),
                    emit_float_range_arbitrary(name, min_num, min_den, max_num, max_den),
                )
            } else if max_scale.is_none()
                && !is_bare_decimal_type(inner_ty)
                && !is_qualified_decimal_type(inner_ty)
                && let (Ok((min_num, min_den)), Ok((max_num, max_den))) =
                    (decimal_to_rational(*min), decimal_to_rational(*max))
            {
                if i128::from(min_num) * i128::from(max_den)
                    > i128::from(max_num) * i128::from(min_den)
                {
                    return Err(syn::Error::new(
                        name.span(),
                        "float/decimal range minimum must be <= maximum",
                    ));
                }
                (
                    expand_float_or_decimal_range(
                        header,
                        (*min, *max),
                        ((min_num, min_den), (max_num, max_den)),
                        emit,
                    ),
                    emit_float_or_decimal_arbitrary(
                        name,
                        min.mantissa,
                        *min.scale.as_inner(),
                        max.mantissa,
                        *max.scale.as_inner(),
                        min_num,
                        min_den,
                        max_num,
                        max_den,
                    ),
                )
            } else {
                if let Some(bound) = [min, max]
                    .into_iter()
                    .find(|bound| bound.mantissa.unsigned_abs() > verin_core::DECIMAL_MAX_MANTISSA)
                {
                    return Err(syn::Error::new(
                        bound.span,
                        "decimal bound mantissa exceeds 96-bit `Decimal` range",
                    ));
                }
                if min.cmp_value(*max).is_gt() {
                    return Err(syn::Error::new(
                        min.span,
                        "decimal range minimum must be <= maximum",
                    ));
                }
                let (spec, allowed_scale) = match max_scale {
                    Some(ms) => (DecimalSpec::RangeAndScale(*min, *max, *ms), *ms.as_inner()),
                    None => (DecimalSpec::RangeOnly(*min, *max), verin_core::DECIMAL_MAX_SCALE),
                };
                (
                    expand_decimal(header, spec, emit),
                    emit_decimal_arbitrary(
                        name,
                        min.mantissa,
                        *min.scale.as_inner(),
                        max.mantissa,
                        *max.scale.as_inner(),
                        allowed_scale,
                    ),
                )
            }
        }
    };

    let suffix_guards = crate::wrap_with_attrs(&allow_dep, suffix_guards);
    let arb_impl = crate::wrap_with_attrs(&allow_dep, emit.proptest.apply(name, arb_impl));
    Ok(quote! {
        #suffix_guards
        #body
        #arb_impl
    })
}

#[derive(Clone, Copy)]
enum DecimalSpec {
    RangeOnly(DecimalLit, DecimalLit),
    ScaleOnly(DecimalScale),
    RangeAndScale(DecimalLit, DecimalLit, DecimalScale),
}

/// The carrier as resolved by the `DomainType` impl. Generated code uses this
/// beside its own names so local masks cannot shadow caller macros.
fn raw_projection(name: &Ident) -> TokenStream {
    quote!(<#name as ::verin::DomainType>::Raw)
}

fn emit_domain_standard_impls(
    header: BoundaryHeader<'_>,
    pred_ty: &TokenStream,
    allow_dep: &TokenStream,
    emit: &crate::EmitControls,
    json_unique: crate::ValueJsonUnique,
    max_cardinality: &TokenStream,
) -> TokenStream {
    let BoundaryHeader { name, inner_ty, err_name, .. } = header;
    let value_flags = emit.value_flags_body(false, None);
    let value_json_unique = emit.value_json_unique_body(json_unique);
    let manual_serde = crate::wrap_with_attrs(allow_dep, emit.apply_manual_serde_check(name));
    let manual_schemars = crate::wrap_with_attrs(allow_dep, emit.apply_manual_schemars_check(name));
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let local_masks = crate::emit_local_masks(&[&raw_var, &fmt_var]);
    let owner = crate::owner_binding(name, proc_macro2::Span::mixed_site());
    let owner_mask = crate::emit_local_masks(&[&owner]);
    let raw_ty = raw_projection(name);
    let value_non_json_map_key =
        emit.value_non_json_map_key_body(crate::ValueNonJsonMapKey::Delegate(raw_ty.clone()));
    let opaque_verus = crate::verus_emit::emit_opaque_ex_type_spec(name, None, None, allow_dep);
    quote! {
        #opaque_verus

        #allow_dep
        const _: () = {
            #owner_mask

            impl ::verin::DomainType for #name {
                type Raw = #inner_ty;
                type Predicate = #pred_ty;
                type Error = #err_name;

                #[inline]
                fn try_new(#owner: Self::Raw) -> ::core::result::Result<Self, Self::Error> {
                    Self::try_new(#owner)
                }

                #[inline]
                fn as_inner(&self) -> &Self::Raw {
                    Self::as_inner(self)
                }

                #[inline]
                fn into_inner(self) -> Self::Raw {
                    Self::into_inner(self)
                }

                #[inline]
                fn as_refined(&self) -> &::verin::Refined<Self::Raw, Self::Predicate> {
                    &self.0
                }

                #[inline]
                fn into_refined(self) -> ::verin::Refined<Self::Raw, Self::Predicate> {
                    self.0
                }

                #[inline]
                fn from_refined(
                    #owner: ::verin::Refined<Self::Raw, Self::Predicate>,
                ) -> Self {
                    Self(#owner)
                }

                #[inline]
                fn schema() -> ::verin::Schema {
                    <Self::Predicate as ::verin::PredicateSchema<Self::Raw>>::schema()
                }
            }
        };

        #allow_dep
        const _: () = {
            #local_masks

            impl ::verin::__private::ValueSeal for #name {}

            impl ::verin::Value for #name {
                #value_flags
                #value_json_unique
                #value_non_json_map_key
                #max_cardinality
            }

            impl ::core::convert::AsRef<#raw_ty> for #name {
                #[inline]
                fn as_ref(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }
            }

            impl ::core::borrow::Borrow<#raw_ty> for #name {
                #[inline]
                fn borrow(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }
            }

            impl ::core::fmt::Display for #name {
                #[inline]
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    ::core::fmt::Display::fmt(&self.0, #fmt_var)
                }
            }

            impl ::core::convert::TryFrom<#raw_ty> for #name {
                type Error = #err_name;

                #[inline]
                fn try_from(#raw_var: #raw_ty) -> ::core::result::Result<Self, Self::Error> {
                    Self::try_new(#raw_var)
                }
            }
        };

        #manual_serde
        #manual_schemars
    }
}

#[allow(clippy::too_many_lines)]
fn expand_float_range(
    header: BoundaryHeader<'_>,
    (min_num, min_den): (i64, u64),
    (max_num, max_den): (i64, u64),
    emit: &crate::EmitControls,
) -> TokenStream {
    let BoundaryHeader { vis, name, attrs, inner_ty, err_name } = header;
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let refined_var = crate::fresh_hygienic_ident("__verin_refined", &reserved);
    let val_var = crate::fresh_hygienic_ident("__verin_val", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let local_masks =
        crate::emit_local_masks(&[&raw_var, &refined_var, &val_var, &err_var, &fmt_var, &str_var]);
    let pred_ty = quote! { ::verin::FloatInRange<#min_num, #min_den, #max_num, #max_den> };
    let gate_ty = quote! {
        ::verin::__private::FloatCarrierRangeGate<#inner_ty, #min_num, #min_den, #max_num, #max_den>
    };
    let range_gate_ty = quote! {
        ::verin::__private::FloatRangeGate<#min_num, #min_den, #max_num, #max_den>
    };
    let allow_dep = crate::domain_allow(attrs);
    let raw_ty = raw_projection(name);
    let raw_gate_ty = quote! {
        ::verin::__private::FloatCarrierRangeGate<#raw_ty, #min_num, #min_den, #max_num, #max_den>
    };
    let standard_impls = emit_domain_standard_impls(
        header,
        &pred_ty,
        &allow_dep,
        emit,
        crate::ValueJsonUnique::None,
        &TokenStream::new(),
    );
    let serde_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_serde(emit_refined_serde(name, inner_ty, &pred_ty)),
    );
    let schema_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_schemars(emit_float_json_schema(name, inner_ty)),
    );
    quote! {
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when constructing this float domain type.
        #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Value was IEEE-754 `NaN`.
            IsNan,
            /// Value was positive or negative infinity.
            IsInfinite,
            /// Value fell below the allowed inclusive minimum.
            BelowMin {
                /// Rejected value.
                value: #inner_ty,
            },
            /// Value exceeded the allowed inclusive maximum.
            AboveMax {
                /// Rejected value.
                value: #inner_ty,
            },
        }

        #allow_dep
        const _: () = {
            #local_masks

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    let #err_var: ::verin::FloatRangeError<#raw_ty> = match *self {
                        Self::IsNan => ::verin::FloatRangeError::IsNan,
                        Self::IsInfinite => ::verin::FloatRangeError::IsInfinite,
                        Self::BelowMin { value: #val_var } => ::verin::FloatRangeError::BelowMin {
                            value: #val_var,
                            bound: <#range_gate_ty>::MIN_F64,
                            effective_f32: <#raw_gate_ty>::EFFECTIVE_MIN_F32,
                        },
                        Self::AboveMax { value: #val_var } => ::verin::FloatRangeError::AboveMax {
                            value: #val_var,
                            bound: <#range_gate_ty>::MAX_F64,
                            effective_f32: <#raw_gate_ty>::EFFECTIVE_MAX_F32,
                        },
                    };
                    ::core::fmt::Display::fmt(&#err_var, #fmt_var)
                }
            }

            impl ::core::error::Error for #err_name {}

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate `raw` (rejecting `NaN`, `±inf`, and out-of-range values).
                ///
                /// # Errors
                ///
                /// Returns an error variant when `raw` violates the float invariant.
                #[inline]
                #vis fn try_new(#raw_var: #raw_ty) -> ::core::result::Result<Self, #err_name> {
                    match ::verin::Refined::<#raw_ty, #pred_ty>::try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::FloatRangeError::IsNan) => {
                            ::core::result::Result::Err(#err_name::IsNan)
                        }
                        ::core::result::Result::Err(::verin::FloatRangeError::IsInfinite) => {
                            ::core::result::Result::Err(#err_name::IsInfinite)
                        }
                        ::core::result::Result::Err(::verin::FloatRangeError::BelowMin { value: #val_var, .. }) => {
                            ::core::result::Result::Err(#err_name::BelowMin { value: #val_var })
                        }
                        ::core::result::Result::Err(::verin::FloatRangeError::AboveMax { value: #val_var, .. }) => {
                            ::core::result::Result::Err(#err_name::AboveMax { value: #val_var })
                        }
                    }
                }

                /// Zero-cost shared borrow of the underlying float.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying float.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = ::verin::ParseError<<#raw_ty as ::core::str::FromStr>::Err, #err_name>;

                #[inline]
                fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                    let #raw_var = ::core::result::Result::map_err(
                        <#raw_ty as ::core::str::FromStr>::from_str(#str_var),
                        ::verin::ParseError::Parse,
                    )?;
                    ::core::result::Result::map_err(Self::try_new(#raw_var), ::verin::ParseError::Domain)
                }
            }
        };

        #standard_impls

        #serde_impls
        #schema_impls
    }
}

#[allow(clippy::too_many_lines)]
fn expand_float_finite(header: BoundaryHeader<'_>, emit: &crate::EmitControls) -> TokenStream {
    let BoundaryHeader { vis, name, attrs, inner_ty, err_name } = header;
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let refined_var = crate::fresh_hygienic_ident("__verin_refined", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let local_masks = crate::emit_local_masks(&[&raw_var, &refined_var, &fmt_var, &str_var]);
    let pred_ty = quote! { ::verin::Finite };
    let allow_dep = crate::domain_allow(attrs);
    let raw_ty = raw_projection(name);
    let standard_impls = emit_domain_standard_impls(
        header,
        &pred_ty,
        &allow_dep,
        emit,
        crate::ValueJsonUnique::None,
        &TokenStream::new(),
    );
    let serde_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_serde(emit_refined_serde(name, inner_ty, &pred_ty)),
    );
    let schema_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_schemars(emit_float_json_schema(name, inner_ty)),
    );
    quote! {
        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when constructing this finite float type.
        #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Value was IEEE-754 `NaN`.
            IsNan,
            /// Value was positive or negative infinity.
            IsInfinite,
        }

        #allow_dep
        const _: () = {
            #local_masks

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self {
                        Self::IsNan => {
                            ::core::fmt::Formatter::write_str(#fmt_var, "floating-point value must not be NaN")
                        }
                        Self::IsInfinite => {
                            ::core::fmt::Formatter::write_str(#fmt_var, "floating-point value must be finite")
                        }
                    }
                }
            }

            impl ::core::error::Error for #err_name {}

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate `raw` is neither `NaN` nor infinite.
                ///
                /// # Errors
                ///
                /// Returns `IsNan` or `IsInfinite` when `raw` is non-finite.
                #[inline]
                #vis fn try_new(#raw_var: #raw_ty) -> ::core::result::Result<Self, #err_name> {
                    match ::verin::Refined::<#raw_ty, #pred_ty>::try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::FiniteError::IsNan) => {
                            ::core::result::Result::Err(#err_name::IsNan)
                        }
                        ::core::result::Result::Err(::verin::FiniteError::IsInfinite) => {
                            ::core::result::Result::Err(#err_name::IsInfinite)
                        }
                    }
                }

                /// Zero-cost shared borrow of the underlying float.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying float.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = ::verin::ParseError<<#raw_ty as ::core::str::FromStr>::Err, #err_name>;

                #[inline]
                fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                    let #raw_var = ::core::result::Result::map_err(
                        <#raw_ty as ::core::str::FromStr>::from_str(#str_var),
                        ::verin::ParseError::Parse,
                    )?;
                    ::core::result::Result::map_err(Self::try_new(#raw_var), ::verin::ParseError::Domain)
                }
            }
        };

        #standard_impls

        #serde_impls
        #schema_impls
    }
}

#[allow(clippy::too_many_lines)]
fn expand_decimal(
    header: BoundaryHeader<'_>,
    spec: DecimalSpec,
    emit: &crate::EmitControls,
) -> TokenStream {
    let BoundaryHeader { vis, name, attrs, inner_ty, err_name } = header;
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let refined_var = crate::fresh_hygienic_ident("__verin_refined", &reserved);
    let val_var = crate::fresh_hygienic_ident("__verin_val", &reserved);
    let actual_var = crate::fresh_hygienic_ident("__verin_actual", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let local_masks = crate::emit_local_masks(&[
        &raw_var,
        &refined_var,
        &val_var,
        &actual_var,
        &err_var,
        &fmt_var,
        &str_var,
    ]);
    let mut gates = Vec::new();
    let mut err_variants = Vec::new();
    let mut display_arms = Vec::new();

    let push_range = |min: DecimalLit,
                      max: DecimalLit,
                      gates: &mut Vec<TokenStream>,
                      err_variants: &mut Vec<TokenStream>,
                      display_arms: &mut Vec<TokenStream>| {
        let min_m = min.mantissa;
        let min_s = *min.scale.as_inner();
        let max_m = max.mantissa;
        let max_s = *max.scale.as_inner();
        gates.push(quote! {
            const _: () = ::verin::__private::force_gate::<
                ::verin::__private::DecimalRangeGate<#min_m, #min_s, #max_m, #max_s>,
            >();
        });
        err_variants.push(quote! {
            /// Value fell below the allowed inclusive minimum.
            BelowMin {
                /// Rejected value.
                value: #inner_ty,
            },
            /// Value exceeded the allowed inclusive maximum.
            AboveMax {
                /// Rejected value.
                value: #inner_ty,
            },
        });
        display_arms.push(quote! {
            Self::BelowMin { value: #val_var } => {
                ::core::write!(#fmt_var, "value {} is below the allowed minimum", #val_var)
            }
            Self::AboveMax { value: #val_var } => {
                ::core::write!(#fmt_var, "value {} exceeds the allowed maximum", #val_var)
            }
        });
        quote! { ::verin::DecimalInRange<#min_m, #min_s, #max_m, #max_s> }
    };

    let push_scale = |ms: DecimalScale,
                      gates: &mut Vec<TokenStream>,
                      err_variants: &mut Vec<TokenStream>,
                      display_arms: &mut Vec<TokenStream>| {
        let ms = *ms.as_inner();
        gates.push(quote! {
            const _: () = ::verin::__private::force_gate::<
                ::verin::__private::DecimalScaleGate<#ms>,
            >();
        });
        err_variants.push(quote! {
            /// Value had more fractional decimal digits than allowed.
            ScaleExceedsMax {
                /// Observed normalized decimal scale (fractional digits without trailing zeros).
                actual: ::core::primitive::u32,
            },
        });
        display_arms.push(quote! {
            Self::ScaleExceedsMax { actual: #actual_var } => {
                ::core::write!(#fmt_var, "decimal scale {} exceeds allowed maximum", #actual_var)
            }
        });
        quote! { ::verin::DecimalMaxScale<#ms> }
    };

    let (pred_ty, map_err) = match spec {
        DecimalSpec::RangeAndScale(min, max, ms) => {
            let rp = push_range(min, max, &mut gates, &mut err_variants, &mut display_arms);
            let sp = push_scale(ms, &mut gates, &mut err_variants, &mut display_arms);
            let min_m = min.mantissa;
            let min_s = *min.scale.as_inner();
            let max_m = max.mantissa;
            let max_s = *max.scale.as_inner();
            let ms = *ms.as_inner();
            gates.push(quote! {
                const _: () = ::verin::__private::force_gate::<
                    ::verin::__private::DecimalRangeScaleGate<#min_m, #min_s, #max_m, #max_s, #ms>,
                >();
            });
            (
                quote! { ::verin::And<#rp, #sp> },
                quote! {
                    match #err_var {
                        ::verin::Either::Left(::verin::RangeError::BelowMin { value: #val_var }) => {
                            #err_name::BelowMin { value: #val_var }
                        }
                        ::verin::Either::Left(::verin::RangeError::AboveMax { value: #val_var }) => {
                            #err_name::AboveMax { value: #val_var }
                        }
                        ::verin::Either::Right(::verin::DecimalScaleError { actual: #actual_var }) => {
                            #err_name::ScaleExceedsMax { actual: #actual_var }
                        }
                    }
                },
            )
        }
        DecimalSpec::RangeOnly(min, max) => {
            let rp = push_range(min, max, &mut gates, &mut err_variants, &mut display_arms);
            (
                rp,
                quote! {
                    match #err_var {
                        ::verin::RangeError::BelowMin { value: #val_var } => {
                            #err_name::BelowMin { value: #val_var }
                        }
                        ::verin::RangeError::AboveMax { value: #val_var } => {
                            #err_name::AboveMax { value: #val_var }
                        }
                    }
                },
            )
        }
        DecimalSpec::ScaleOnly(ms) => {
            let sp = push_scale(ms, &mut gates, &mut err_variants, &mut display_arms);
            (
                sp,
                quote! {
                    match #err_var {
                        ::verin::DecimalScaleError { actual: #actual_var } => {
                            #err_name::ScaleExceedsMax { actual: #actual_var }
                        }
                    }
                },
            )
        }
    };

    let allow_dep = crate::domain_allow(attrs);
    let raw_ty = raw_projection(name);
    let standard_impls = emit_domain_standard_impls(
        header,
        &pred_ty,
        &allow_dep,
        emit,
        crate::ValueJsonUnique::None,
        &TokenStream::new(),
    );
    let serde_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_serde(emit_decimal_serde(name, inner_ty, &pred_ty)),
    );
    let schema_impls =
        crate::wrap_with_attrs(&allow_dep, emit.apply_schemars(emit_decimal_json_schema(name)));

    quote! {
        #(#gates)*

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when constructing this decimal type.
        #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #allow_dep
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            #(#err_variants)*
        }

        #allow_dep
        const _: () = {
            #local_masks

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self {
                        #(#display_arms)*
                    }
                }
            }

            impl ::core::error::Error for #err_name {}

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate `raw` against the decimal domain invariant.
                ///
                /// # Errors
                ///
                /// Returns an error variant when `raw` violates range or scale bounds.
                #[inline]
                #vis fn try_new(#raw_var: #raw_ty) -> ::core::result::Result<Self, #err_name> {
                    match ::verin::Refined::<#raw_ty, #pred_ty>::try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(#err_var) => ::core::result::Result::Err(#map_err),
                    }
                }

                /// Zero-cost shared borrow of the underlying decimal.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying decimal.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = ::verin::ParseError<<#raw_ty as ::core::str::FromStr>::Err, #err_name>;

                #[inline]
                fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                    let #raw_var = ::core::result::Result::map_err(
                        <#raw_ty as ::core::str::FromStr>::from_str(#str_var),
                        ::verin::ParseError::Parse,
                    )?;
                    ::core::result::Result::map_err(Self::try_new(#raw_var), ::verin::ParseError::Domain)
                }
            }
        };

        #standard_impls

        #serde_impls
        #schema_impls
    }
}

pub fn expand_int_or_decimal_range_with_emit(
    vis: &Visibility,
    name: &Ident,
    attrs: &[Attribute],
    inner_ty: &Type,
    min: i128,
    max: i128,
    emit: &crate::EmitControls,
) -> TokenStream {
    let err_name = format_ident!("{}Error", crate::unraw_ident(name));
    let header = BoundaryHeader { vis, name, attrs, inner_ty, err_name: &err_name };
    let body = expand_int_or_decimal_range(header, min, max, emit);
    let allow_dep = crate::domain_allow(attrs);
    let arb_impl = crate::wrap_with_attrs(
        &allow_dep,
        emit.proptest.apply(name, emit_int_or_decimal_arbitrary(name, min, max)),
    );
    quote! {
        #body
        #arb_impl
    }
}

#[allow(clippy::too_many_lines)]
fn expand_int_or_decimal_range(
    header: BoundaryHeader<'_>,
    min: i128,
    max: i128,
    emit: &crate::EmitControls,
) -> TokenStream {
    let BoundaryHeader { vis, name, attrs, inner_ty, err_name } = header;
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let refined_var = crate::fresh_hygienic_ident("__verin_refined", &reserved);
    let val_var = crate::fresh_hygienic_ident("__verin_val", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let local_masks =
        crate::emit_local_masks(&[&raw_var, &refined_var, &val_var, &fmt_var, &str_var]);
    let pred_ty = quote! {
        <#inner_ty as ::verin::__private::IntOrDecimalRange<#min, #max>>::Predicate
    };
    let gate_ty = quote! {
        <#inner_ty as ::verin::__private::IntOrDecimalRange<#min, #max>>::Gate
    };
    let allow_dep = crate::domain_allow(attrs);
    let raw_ty = raw_projection(name);
    let pred_proj = quote!(<#name as ::verin::DomainType>::Predicate);
    let standard_impls = emit_domain_standard_impls(
        header,
        &pred_ty,
        &allow_dep,
        emit,
        crate::ValueJsonUnique::DelegateKey(raw_ty.clone()),
        &quote! {
            const __VERIN_MAX_CARDINALITY: ::core::option::Option<::core::primitive::u128> =
                <#raw_ty as ::verin::__private::IntOrDecimalRange<#min, #max>>::MAX_CARDINALITY;
        },
    );
    let wire_impls = emit.apply_wire_injective(emit_delegated_wire_injective(
        name,
        &syn::Generics::default(),
        &[],
    ));
    let emit_range_serde = emit.apply_serde(emit_refined_serde(name, inner_ty, &pred_ty));
    let serde_impls = crate::wrap_with_attrs(&allow_dep, quote! { #wire_impls #emit_range_serde });
    let schema_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_schemars(emit_int_or_decimal_json_schema(name, min, max)),
    );

    quote! {
        #allow_dep
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when constructing this type.
        #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #allow_dep
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Value fell below the allowed inclusive minimum.
            BelowMin {
                /// Rejected value.
                value: #inner_ty,
            },
            /// Value exceeded the allowed inclusive maximum.
            AboveMax {
                /// Rejected value.
                value: #inner_ty,
            },
        }

        #allow_dep
        const _: () = {
            #local_masks

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self {
                        Self::BelowMin { value: #val_var } => {
                            ::core::write!(#fmt_var, "value {} is below the allowed minimum", #val_var)
                        }
                        Self::AboveMax { value: #val_var } => {
                            ::core::write!(#fmt_var, "value {} exceeds the allowed maximum", #val_var)
                        }
                    }
                }
            }

            impl ::core::error::Error for #err_name {}

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate `raw` against the domain range invariant.
                ///
                /// # Errors
                ///
                /// Returns an error variant when `raw` violates the range bounds.
                #[inline]
                #vis fn try_new(#raw_var: #raw_ty) -> ::core::result::Result<Self, #err_name> {
                    match ::verin::Refined::<#raw_ty, #pred_proj>::try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => ::core::result::Result::Ok(Self(#refined_var)),
                        ::core::result::Result::Err(::verin::RangeError::BelowMin { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::BelowMin { value: #val_var })
                        }
                        ::core::result::Result::Err(::verin::RangeError::AboveMax { value: #val_var }) => {
                            ::core::result::Result::Err(#err_name::AboveMax { value: #val_var })
                        }
                    }
                }

                /// Zero-cost shared borrow of the underlying value.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying value.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = ::verin::ParseError<<#raw_ty as ::core::str::FromStr>::Err, #err_name>;

                #[inline]
                fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                    let #raw_var = ::core::result::Result::map_err(
                        <#raw_ty as ::core::str::FromStr>::from_str(#str_var),
                        ::verin::ParseError::Parse,
                    )?;
                    ::core::result::Result::map_err(Self::try_new(#raw_var), ::verin::ParseError::Domain)
                }
            }
        };

        #standard_impls

        #serde_impls
        #schema_impls
    }
}

#[allow(clippy::too_many_lines)]
fn expand_float_or_decimal_range(
    header: BoundaryHeader<'_>,
    (min, max): (DecimalLit, DecimalLit),
    ((min_num, min_den), (max_num, max_den)): ((i64, u64), (i64, u64)),
    emit: &crate::EmitControls,
) -> TokenStream {
    let BoundaryHeader { vis, name, attrs, inner_ty, err_name } = header;
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let local_masks = crate::emit_local_masks(&[&raw_var, &str_var]);
    let min_m = min.mantissa;
    let min_s = *min.scale.as_inner();
    let max_m = max.mantissa;
    let max_s = *max.scale.as_inner();
    let pred_ty = quote! {
        <#inner_ty as ::verin::__private::FloatOrDecimalRange<
            #min_m, #min_s, #max_m, #max_s, #min_num, #min_den, #max_num, #max_den
        >>::Predicate
    };
    let gate_ty = quote! {
        <#inner_ty as ::verin::__private::FloatOrDecimalRange<
            #min_m, #min_s, #max_m, #max_s, #min_num, #min_den, #max_num, #max_den
        >>::Gate
    };
    let allow_dep = crate::domain_allow(attrs);
    let raw_ty = raw_projection(name);
    let pred_proj = quote!(<#name as ::verin::DomainType>::Predicate);
    let standard_impls = emit_domain_standard_impls(
        header,
        &pred_ty,
        &allow_dep,
        emit,
        crate::ValueJsonUnique::None,
        &TokenStream::new(),
    );
    let serde_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_serde(emit_refined_serde(name, inner_ty, &pred_ty)),
    );
    let schema_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_schemars(emit_float_or_decimal_json_schema(
            name, min_m, min_s, max_m, max_s, min_num, min_den, max_num, max_den,
        )),
    );

    quote! {
        #allow_dep
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#inner_ty, #pred_ty>);

        /// Domain validation error returned when constructing this domain type.
        #allow_dep
        #vis type #err_name = <#pred_ty as ::verin::Predicate<#inner_ty>>::Error;

        #allow_dep
        const _: () = {
            #local_masks

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate `raw` against the domain range invariant.
                ///
                /// # Errors
                ///
                /// Returns an error when `raw` violates the range invariant.
                #[inline]
                #vis fn try_new(#raw_var: #raw_ty) -> ::core::result::Result<Self, #err_name> {
                    ::core::result::Result::map(
                        ::verin::Refined::<#raw_ty, #pred_proj>::try_new(#raw_var),
                        Self,
                    )
                }

                /// Zero-cost shared borrow of the underlying value.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying value.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = ::verin::ParseError<<#raw_ty as ::core::str::FromStr>::Err, #err_name>;

                #[inline]
                fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                    let #raw_var = ::core::result::Result::map_err(
                        <#raw_ty as ::core::str::FromStr>::from_str(#str_var),
                        ::verin::ParseError::Parse,
                    )?;
                    ::core::result::Result::map_err(Self::try_new(#raw_var), ::verin::ParseError::Domain)
                }
            }
        };

        #standard_impls

        #serde_impls
        #schema_impls
    }
}

/// Emit a zero-cost compile-time identity check pinning `inner_ty` to the exact
/// canonical carrier type `expected_ty` at `inner_ty.span()` so wrong-carrier
/// domains fail with a single `E0308` mismatch instead of cascading trait errors.
pub(crate) fn emit_exact_carrier_check(
    expected_ty: &TokenStream,
    inner_ty: &Type,
    allow_dep: &TokenStream,
) -> TokenStream {
    let val_mask_ident = syn::Ident::new("__verin_val", proc_macro2::Span::call_site());
    let val_mask = crate::emit_local_masks(&[&val_mask_ident]);
    let identity_closure = quote::quote_spanned! { inner_ty.span() => |__verin_val| __verin_val };
    quote! {
        const _: () = {
            #allow_dep
            const _: fn(#expected_ty) -> #inner_ty = {
                #val_mask
                #identity_closure
            };
        };
    }
}

#[allow(clippy::too_many_lines)]
fn expand_http_url(header: BoundaryHeader<'_>, emit: &crate::EmitControls) -> TokenStream {
    let BoundaryHeader { vis, name, attrs, inner_ty, err_name } = header;
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let actual_var = crate::fresh_hygienic_ident("__verin_actual", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let local_masks =
        crate::emit_local_masks(&[&raw_var, &actual_var, &err_var, &fmt_var, &str_var]);
    let pred_ty = quote! { ::verin::HttpUrl };
    let allow_dep = crate::domain_allow(attrs);
    let relaxed_attrs = crate::relax_deprecated_expect(attrs);
    let canonical_ty: Type = syn::parse_quote!(::verin::__private::Url);
    let carrier_check = emit_exact_carrier_check(&quote!(#canonical_ty), inner_ty, &allow_dep);
    let canonical_header =
        BoundaryHeader { attrs: &relaxed_attrs, inner_ty: &canonical_ty, ..header };
    let raw_ty = raw_projection(name);
    let standard_impls = emit_domain_standard_impls(
        canonical_header,
        &pred_ty,
        &allow_dep,
        emit,
        crate::ValueJsonUnique::Key,
        &TokenStream::new(),
    );
    let wire_impls = emit.apply_wire_injective(emit_wire_injective(name));
    let url_serde = emit.apply_serde(emit_url_serde(name));
    let serde_impls = crate::wrap_with_attrs(&allow_dep, quote! { #wire_impls #url_serde });
    let schema_impls =
        crate::wrap_with_attrs(&allow_dep, emit.apply_schemars(emit_http_url_json_schema(name)));
    quote! {
        #carrier_check

        #(#relaxed_attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#canonical_ty, #pred_ty>);

        /// Domain validation error returned when parsing or validating an HTTP/HTTPS URL.
        #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Raw or canonical URL exceeded 2,048 bytes.
            TooLong {
                /// Observed byte length.
                actual: ::core::primitive::usize,
            },
            /// Input could not be parsed as a valid URL.
            InvalidUrl,
            /// Scheme was neither `http` nor `https`.
            UnsupportedScheme,
            /// URL contained embedded credentials (`user:pass@`).
            HasUserinfo,
            /// URL contained a `#fragment`.
            HasFragment,
            /// URL was not in canonical `http://`/`https://` wire form or
            /// changed when its own text was re-parsed.
            NotCanonical,
        }

        #allow_dep
        const _: () = {
            #local_masks

            impl #err_name {
                fn from_core(#err_var: ::verin::HttpUrlError) -> Self {
                    match #err_var {
                        ::verin::HttpUrlError::TooLong { actual: #actual_var } => {
                            Self::TooLong { actual: #actual_var }
                        }
                        ::verin::HttpUrlError::InvalidUrl => Self::InvalidUrl,
                        ::verin::HttpUrlError::UnsupportedScheme => Self::UnsupportedScheme,
                        ::verin::HttpUrlError::HasUserinfo => Self::HasUserinfo,
                        ::verin::HttpUrlError::HasFragment => Self::HasFragment,
                        ::verin::HttpUrlError::NotCanonical => Self::NotCanonical,
                    }
                }
            }

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self {
                        Self::TooLong { actual: #actual_var } => {
                            ::core::write!(#fmt_var, "URL byte length {} exceeds 2048-byte limit", #actual_var)
                        }
                        Self::InvalidUrl => {
                            ::core::fmt::Formatter::write_str(#fmt_var, "input is not a valid URL")
                        }
                        Self::UnsupportedScheme => ::core::fmt::Formatter::write_str(
                            #fmt_var,
                            "URL scheme must be `http` or `https`",
                        ),
                        Self::HasUserinfo => ::core::fmt::Formatter::write_str(
                            #fmt_var,
                            "URL must not contain embedded credentials",
                        ),
                        Self::HasFragment => ::core::fmt::Formatter::write_str(
                            #fmt_var,
                            "URL must not contain a `#fragment`",
                        ),
                        Self::NotCanonical => ::core::fmt::Formatter::write_str(
                            #fmt_var,
                            "URL must use canonical http/https wire form and round-trip when re-parsed",
                        ),
                    }
                }
            }

            impl ::core::error::Error for #err_name {}

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate an already-parsed URL against the hardened `http_url` policy.
                ///
                /// # Errors
                ///
                /// Returns an error variant when the URL exceeds 2,048 bytes, violates
                /// scheme, userinfo, or fragment restrictions, or changes when its own
                /// text is parsed again.
                #[inline]
                #vis fn try_new(#raw_var: #raw_ty) -> ::core::result::Result<Self, #err_name> {
                    ::core::result::Result::map_err(
                        ::core::result::Result::map(
                            ::verin::Refined::<#raw_ty, #pred_ty>::try_new(#raw_var),
                            Self,
                        ),
                        #err_name::from_core,
                    )
                }

                /// Return the verified host string of this HTTP/HTTPS URL.
                #[inline]
                #[must_use]
                #vis fn host_str(&self) -> &::core::primitive::str {
                    ::core::option::Option::unwrap_or(
                        ::verin::__private::Url::host_str(::verin::Refined::as_inner(&self.0)),
                        "",
                    )
                }

                /// Zero-cost shared borrow of the underlying URL.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying URL.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::core::convert::AsRef<::core::primitive::str> for #name {
                #[inline]
                fn as_ref(&self) -> &::core::primitive::str {
                    ::verin::__private::Url::as_str(::verin::Refined::as_inner(&self.0))
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = #err_name;

                #[inline]
                fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                    ::core::result::Result::map_err(
                        ::core::result::Result::map(::verin::parse_http_url(#str_var), Self),
                        #err_name::from_core,
                    )
                }
            }
        };

        #standard_impls

        #serde_impls
        #schema_impls
    }
}

#[allow(clippy::too_many_lines)]
fn expand_uuid_version(
    header: BoundaryHeader<'_>,
    version: Rfc9562Version,
    emit: &crate::EmitControls,
) -> TokenStream {
    let BoundaryHeader { vis, name, attrs, inner_ty, err_name } = header;
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let expected_var = crate::fresh_hygienic_ident("__verin_expected", &reserved);
    let actual_var = crate::fresh_hygienic_ident("__verin_actual", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let local_masks = crate::emit_local_masks(&[
        &raw_var,
        &expected_var,
        &actual_var,
        &err_var,
        &fmt_var,
        &str_var,
    ]);
    let version_u8 = version.as_u8();
    let pred_ty = quote! { ::verin::UuidVersion<#version_u8> };
    let gate_ty = quote! { ::verin::__private::UuidVersionGate<#version_u8> };
    let allow_dep = crate::domain_allow(attrs);
    let relaxed_attrs = crate::relax_deprecated_expect(attrs);
    let canonical_ty: Type = syn::parse_quote!(::verin::__private::Uuid);
    let carrier_check = emit_exact_carrier_check(&quote!(#canonical_ty), inner_ty, &allow_dep);
    let canonical_header =
        BoundaryHeader { attrs: &relaxed_attrs, inner_ty: &canonical_ty, ..header };
    let raw_ty = raw_projection(name);
    let standard_impls = emit_domain_standard_impls(
        canonical_header,
        &pred_ty,
        &allow_dep,
        emit,
        crate::ValueJsonUnique::Key,
        &TokenStream::new(),
    );
    let wire_impls = emit.apply_wire_injective(emit_wire_injective(name));
    let uuid_serde = emit.apply_serde(emit_uuid_serde(name, &canonical_ty, &pred_ty));
    let serde_impls = crate::wrap_with_attrs(&allow_dep, quote! { #wire_impls #uuid_serde });
    let schema_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_schemars(emit_uuid_json_schema(name, version)),
    );
    quote! {
        #carrier_check
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#relaxed_attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#canonical_ty, #pred_ty>);

        /// Domain validation error returned when parsing or validating a versioned UUID.
        #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            /// Input string was not a canonical 36-byte hyphenated UUID.
            InvalidFormat,
            /// UUID variant bits were not RFC 4122 / RFC 9562 (`10xx`).
            InvalidVariant,
            /// UUID version nibble did not match the required RFC 9562 version.
            WrongVersion {
                /// Required RFC 9562 version (`1`, `3`, `4`, `5`, `6`, `7`, or `8`).
                expected: ::core::primitive::u8,
                /// Observed 4-bit version nibble (`0..=15`).
                actual: ::core::primitive::u8,
            },
        }

        #allow_dep
        const _: () = {
            #local_masks

            impl #err_name {
                fn from_core(#err_var: ::verin::UuidVersionError) -> Self {
                    match #err_var {
                        ::verin::UuidVersionError::InvalidFormat => Self::InvalidFormat,
                        ::verin::UuidVersionError::InvalidVariant => Self::InvalidVariant,
                        ::verin::UuidVersionError::WrongVersion {
                            expected: #expected_var,
                            actual: #actual_var,
                        } => Self::WrongVersion { expected: #expected_var, actual: #actual_var },
                    }
                }
            }

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self {
                        Self::InvalidFormat => ::core::fmt::Formatter::write_str(
                            #fmt_var,
                            "input is not a canonical 36-byte hyphenated UUID",
                        ),
                        Self::InvalidVariant => ::core::fmt::Formatter::write_str(
                            #fmt_var,
                            "UUID variant must be RFC 4122 / RFC 9562",
                        ),
                        Self::WrongVersion { expected: #expected_var, actual: #actual_var } => {
                            ::core::write!(
                                #fmt_var,
                                "expected UUID version {}, found version {}",
                                #expected_var,
                                #actual_var,
                            )
                        }
                    }
                }
            }

            impl ::core::error::Error for #err_name {}

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate an already-constructed UUID against RFC 4122 / RFC 9562
                /// variant and exact version constraints.
                ///
                /// # Errors
                ///
                /// Returns an error variant when the UUID has a non-RFC-9562 variant
                /// (including nil/max) or a mismatched version nibble.
                #[inline]
                #vis fn try_new(#raw_var: #raw_ty) -> ::core::result::Result<Self, #err_name> {
                    ::core::result::Result::map_err(
                        ::core::result::Result::map(
                            ::verin::Refined::<#raw_ty, #pred_ty>::try_new(#raw_var),
                            Self,
                        ),
                        #err_name::from_core,
                    )
                }

                /// Zero-cost shared borrow of the underlying UUID.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying UUID.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = #err_name;

                #[inline]
                fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                    ::core::result::Result::map_err(
                        ::core::result::Result::map(
                            ::verin::parse_uuid_version::<#version_u8>(#str_var),
                            Self,
                        ),
                        #err_name::from_core,
                    )
                }
            }
        };

        #standard_impls

        #serde_impls
        #schema_impls
    }
}

struct DateRangeTokens {
    pred_ty: TokenStream,
    gate_ty: TokenStream,
    err_variants: TokenStream,
    display_arms: TokenStream,
    map_err: TokenStream,
}

fn date_range_tokens(
    header: BoundaryHeader<'_>,
    constraint: DateRangeConstraint,
    val_var: &Ident,
    fmt_var: &Ident,
    err_var: &Ident,
) -> DateRangeTokens {
    let BoundaryHeader { inner_ty, err_name, .. } = header;
    match constraint {
        DateRangeConstraint::InRange(range) => {
            let (min, max) = (*range.min().as_inner(), *range.max().as_inner());
            DateRangeTokens {
                pred_ty: quote! { ::verin::DateInRange<#min, #max> },
                gate_ty: quote! { ::verin::__private::DateRangeGate<#min, #max> },
                err_variants: quote! {
                    /// Date fell below the allowed inclusive minimum.
                    BelowMin {
                        /// Rejected date.
                        value: #inner_ty,
                    },
                    /// Date exceeded the allowed inclusive maximum.
                    AboveMax {
                        /// Rejected date.
                        value: #inner_ty,
                    },
                },
                display_arms: quote! {
                    Self::BelowMin { value: #val_var } => {
                        ::core::write!(#fmt_var, "value {} is below the allowed minimum", #val_var)
                    }
                    Self::AboveMax { value: #val_var } => {
                        ::core::write!(#fmt_var, "value {} exceeds the allowed maximum", #val_var)
                    }
                },
                map_err: quote! {
                    match #err_var {
                        ::verin::RangeError::BelowMin { value: #val_var } => {
                            #err_name::BelowMin { value: #val_var }
                        }
                        ::verin::RangeError::AboveMax { value: #val_var } => {
                            #err_name::AboveMax { value: #val_var }
                        }
                    }
                },
            }
        }
        DateRangeConstraint::AtLeast(min) => {
            let min = *min.as_inner();
            DateRangeTokens {
                pred_ty: quote! { ::verin::DateAtLeast<#min> },
                gate_ty: quote! { ::verin::__private::DateBoundGate<#min> },
                err_variants: quote! {
                    /// Date fell below the allowed inclusive minimum.
                    BelowMin {
                        /// Rejected date.
                        value: #inner_ty,
                    },
                },
                display_arms: quote! {
                    Self::BelowMin { value: #val_var } => {
                        ::core::write!(#fmt_var, "value {} is below the allowed minimum", #val_var)
                    }
                },
                map_err: quote! {
                    let ::verin::BelowMin { value: #val_var } = #err_var;
                    #err_name::BelowMin { value: #val_var }
                },
            }
        }
        DateRangeConstraint::AtMost(max) => {
            let max = *max.as_inner();
            DateRangeTokens {
                pred_ty: quote! { ::verin::DateAtMost<#max> },
                gate_ty: quote! { ::verin::__private::DateBoundGate<#max> },
                err_variants: quote! {
                    /// Date exceeded the allowed inclusive maximum.
                    AboveMax {
                        /// Rejected date.
                        value: #inner_ty,
                    },
                },
                display_arms: quote! {
                    Self::AboveMax { value: #val_var } => {
                        ::core::write!(#fmt_var, "value {} exceeds the allowed maximum", #val_var)
                    }
                },
                map_err: quote! {
                    let ::verin::AboveMax { value: #val_var } = #err_var;
                    #err_name::AboveMax { value: #val_var }
                },
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
fn expand_date_range(
    header: BoundaryHeader<'_>,
    constraint: DateRangeConstraint,
    emit: &crate::EmitControls,
) -> TokenStream {
    let BoundaryHeader { vis, name, attrs, inner_ty, err_name } = header;
    let mut reserved = std::collections::BTreeSet::new();
    reserved.insert(crate::unraw_ident(name));
    crate::verus_emit::collect_token_idents(quote!(#inner_ty), &mut reserved);
    let raw_var = crate::fresh_hygienic_ident("__verin_raw", &reserved);
    let refined_var = crate::fresh_hygienic_ident("__verin_refined", &reserved);
    let val_var = crate::fresh_hygienic_ident("__verin_val", &reserved);
    let err_var = crate::fresh_hygienic_ident("__verin_err", &reserved);
    let fmt_var = crate::fresh_hygienic_ident("__verin_f", &reserved);
    let str_var = crate::fresh_hygienic_ident("__verin_s", &reserved);
    let local_masks =
        crate::emit_local_masks(&[&raw_var, &refined_var, &val_var, &err_var, &fmt_var, &str_var]);
    let allow_dep = crate::domain_allow(attrs);
    let relaxed_attrs = crate::relax_deprecated_expect(attrs);
    let canonical_ty: Type = syn::parse_quote!(::verin::__private::NaiveDate);
    let carrier_check = emit_exact_carrier_check(&quote!(#canonical_ty), inner_ty, &allow_dep);
    let canonical_header =
        BoundaryHeader { attrs: &relaxed_attrs, inner_ty: &canonical_ty, ..header };
    let DateRangeTokens { pred_ty, gate_ty, err_variants, display_arms, map_err } =
        date_range_tokens(canonical_header, constraint, &val_var, &fmt_var, &err_var);
    let raw_ty = raw_projection(name);
    let max_cardinality = constraint.max_cardinality_tokens();
    let standard_impls = emit_domain_standard_impls(
        canonical_header,
        &pred_ty,
        &allow_dep,
        emit,
        crate::ValueJsonUnique::Key,
        &max_cardinality,
    );
    let wire_impls = emit.apply_wire_injective(emit_wire_injective(name));
    let date_serde = emit.apply_serde(emit_date_serde(name, &canonical_ty, &pred_ty));
    let serde_impls = crate::wrap_with_attrs(&allow_dep, quote! { #wire_impls #date_serde });
    let schema_expr = constraint.schema_expr();
    let schema_impls = crate::wrap_with_attrs(
        &allow_dep,
        emit.apply_schemars(emit_date_json_schema(name, &schema_expr)),
    );
    quote! {
        #carrier_check
        const _: () = ::verin::__private::force_gate::<#gate_ty>();

        #(#relaxed_attrs)*
        #[repr(transparent)]
        #vis struct #name(::verin::Refined<#canonical_ty, #pred_ty>);

        /// Domain validation error returned when constructing this date domain type.
        #[::core::derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash)]
        #allow_dep
        #[allow(clippy::exhaustive_enums)]
        #vis enum #err_name {
            #err_variants
        }

        #allow_dep
        const _: () = {
            #local_masks

            impl ::core::fmt::Display for #err_name {
                fn fmt(&self, #fmt_var: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self {
                        #display_arms
                    }
                }
            }

            impl ::core::error::Error for #err_name {}

            #[allow(clippy::same_name_method)]
            impl #name {
                /// Validate `raw` against the date range domain invariant.
                ///
                /// # Errors
                ///
                /// Returns an error variant when `raw` violates the date bounds.
                #[inline]
                #vis fn try_new(#raw_var: #raw_ty) -> ::core::result::Result<Self, #err_name> {
                    match ::verin::Refined::<#raw_ty, #pred_ty>::try_new(#raw_var) {
                        ::core::result::Result::Ok(#refined_var) => {
                            ::core::result::Result::Ok(Self(#refined_var))
                        }
                        ::core::result::Result::Err(#err_var) => {
                            ::core::result::Result::Err({ #map_err })
                        }
                    }
                }

                /// Zero-cost shared borrow of the underlying date.
                #[inline]
                #[must_use]
                #vis const fn as_inner(&self) -> &#raw_ty {
                    ::verin::Refined::as_inner(&self.0)
                }

                /// Consume this domain value and return the underlying date.
                #[inline]
                #[must_use]
                #vis fn into_inner(self) -> #raw_ty {
                    ::verin::Refined::into_inner(self.0)
                }
            }

            impl ::core::str::FromStr for #name {
                type Err = ::verin::ParseError<::verin::DateParseError, #err_name>;

                #[inline]
                fn from_str(#str_var: &::core::primitive::str) -> ::core::result::Result<Self, Self::Err> {
                    let #raw_var = ::core::result::Result::map_err(
                        ::verin::parse_canonical_naive_date(#str_var),
                        ::verin::ParseError::Parse,
                    )?;
                    ::core::result::Result::map_err(
                        Self::try_new(#raw_var),
                        ::verin::ParseError::Domain,
                    )
                }
            }
        };

        #standard_impls

        #serde_impls
        #schema_impls
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod rfc9562_version {
        pub mod from_clause {
            use super::super::super::Rfc9562Version;

            #[test]
            fn parses_all_seven_rfc9562_clauses_and_rejects_others() {
                assert_eq!(Rfc9562Version::from_clause("uuid_v1"), Some(Rfc9562Version::V1));
                assert_eq!(Rfc9562Version::from_clause("uuid_v3"), Some(Rfc9562Version::V3));
                assert_eq!(Rfc9562Version::from_clause("uuid_v4"), Some(Rfc9562Version::V4));
                assert_eq!(Rfc9562Version::from_clause("uuid_v5"), Some(Rfc9562Version::V5));
                assert_eq!(Rfc9562Version::from_clause("uuid_v6"), Some(Rfc9562Version::V6));
                assert_eq!(Rfc9562Version::from_clause("uuid_v7"), Some(Rfc9562Version::V7));
                assert_eq!(Rfc9562Version::from_clause("uuid_v8"), Some(Rfc9562Version::V8));
                for bad in ["uuid_v0", "uuid_v2", "uuid_v9", "uuid_v10", "uuid_v5x", "uuid", ""] {
                    assert_eq!(Rfc9562Version::from_clause(bad), None);
                }
            }
        }

        pub mod as_u8 {
            use super::super::super::Rfc9562Version;

            #[test]
            fn maps_every_version_to_its_rfc9562_nibble() {
                assert_eq!(Rfc9562Version::V1.as_u8(), 1);
                assert_eq!(Rfc9562Version::V3.as_u8(), 3);
                assert_eq!(Rfc9562Version::V4.as_u8(), 4);
                assert_eq!(Rfc9562Version::V5.as_u8(), 5);
                assert_eq!(Rfc9562Version::V6.as_u8(), 6);
                assert_eq!(Rfc9562Version::V7.as_u8(), 7);
                assert_eq!(Rfc9562Version::V8.as_u8(), 8);
            }
        }
    }

    mod looks_like_float_or_decimal_range {
        use quote::quote;
        use syn::ExprRange;

        use super::super::looks_like_float_or_decimal_range;

        #[test]
        fn identifies_positive_and_negative_float_endpoints() {
            for yes in [
                quote!(0.0..=1.0),
                quote!(-1.5..=2),
                quote!(-2..=1.5),
                quote!(..=1.0),
                quote!(..=-1.5),
                quote!(1f64..=2.0),
                quote!(-1f64..=2.0),
                quote!(-1f32..=1f32),
            ] {
                let range: ExprRange = syn::parse2(yes).unwrap();
                assert!(looks_like_float_or_decimal_range(&range));
            }
            for no in [quote!(0..=10), quote!(-5..=5), quote!(..), quote!("x"..="y")] {
                let range: ExprRange = syn::parse2(no).unwrap();
                assert!(!looks_like_float_or_decimal_range(&range));
            }
        }
    }

    mod parse_decimal_or_float_range {
        use quote::quote;
        use syn::ExprRange;

        use super::super::parse_decimal_or_float_range;

        #[test]
        fn parses_positive_negative_mixed_underscored_and_max_scale_bounds() {
            let r_underscore: ExprRange = syn::parse2(quote!(0.01..=1_000.50)).unwrap();
            let (ulo, uhi) = parse_decimal_or_float_range(&r_underscore).unwrap();
            assert_eq!((ulo.mantissa, *ulo.scale.as_inner()), (1, 2));
            assert_eq!((uhi.mantissa, *uhi.scale.as_inner()), (100_050, 2));

            let r1: ExprRange = syn::parse2(quote!(0.01..=999_999.99)).unwrap();
            let (lo1, hi1) = parse_decimal_or_float_range(&r1).unwrap();
            assert_eq!((lo1.mantissa, *lo1.scale.as_inner()), (1, 2));
            assert_eq!((hi1.mantissa, *hi1.scale.as_inner()), (99_999_999, 2));

            let r2: ExprRange = syn::parse2(quote!(-1.5..=2)).unwrap();
            let (lo2, hi2) = parse_decimal_or_float_range(&r2).unwrap();
            assert_eq!((lo2.mantissa, *lo2.scale.as_inner()), (-15, 1));
            assert_eq!((hi2.mantissa, *hi2.scale.as_inner()), (2, 0));

            let r3: ExprRange = syn::parse2(quote!(-2..=1.5)).unwrap();
            let (lo3, hi3) = parse_decimal_or_float_range(&r3).unwrap();
            assert_eq!((lo3.mantissa, *lo3.scale.as_inner()), (-2, 0));
            assert_eq!((hi3.mantissa, *hi3.scale.as_inner()), (15, 1));

            let r_undotted: ExprRange = syn::parse2(quote!(-1f64..=2f32)).unwrap();
            let (lo_u, hi_u) = parse_decimal_or_float_range(&r_undotted).unwrap();
            assert_eq!(
                (lo_u.mantissa, *lo_u.scale.as_inner(), lo_u.suffix),
                (-1, 0, Some(super::super::FloatSuffix::F64))
            );
            assert_eq!(
                (hi_u.mantissa, *hi_u.scale.as_inner(), hi_u.suffix),
                (2, 0, Some(super::super::FloatSuffix::F32))
            );
            assert_eq!(format!("{:?}", super::super::FloatSuffix::F32), "F32");
            assert_eq!(format!("{:?}", super::super::FloatSuffix::F64), "F64");

            let r_dotted_suffix: ExprRange = syn::parse2(quote!(-1.5f32..=2.5f64)).unwrap();
            let (lo_d, hi_d) = parse_decimal_or_float_range(&r_dotted_suffix).unwrap();
            assert_eq!(
                (lo_d.mantissa, *lo_d.scale.as_inner(), lo_d.suffix),
                (-15, 1, Some(super::super::FloatSuffix::F32))
            );
            assert_eq!(
                (hi_d.mantissa, *hi_d.scale.as_inner(), hi_d.suffix),
                (25, 1, Some(super::super::FloatSuffix::F64))
            );

            let r28: ExprRange = syn::parse2(quote!(0.0000000000000000000000000001..=1.0)).unwrap();
            let (lo28, hi28) = parse_decimal_or_float_range(&r28).unwrap();
            assert_eq!((lo28.mantissa, *lo28.scale.as_inner()), (1, 28));
            assert_eq!((hi28.mantissa, *hi28.scale.as_inner()), (10, 1));

            let r_trim: ExprRange =
                syn::parse2(quote!(0.0..=79228162514264337593543950335.0)).unwrap();
            let (lo_t, hi_t) = parse_decimal_or_float_range(&r_trim).unwrap();
            assert_eq!((lo_t.mantissa, *lo_t.scale.as_inner()), (0, 1));
            assert_eq!(
                (hi_t.mantissa, *hi_t.scale.as_inner()),
                (79_228_162_514_264_337_593_543_950_335_i128, 0)
            );
        }

        #[test]
        fn rejects_non_closed_scientific_excess_scale_overflow_and_non_numeric_bounds() {
            for (bad, expected_msg) in [
                (quote!(0.0..1.0), "closed inclusive range"),
                (quote!(..=1.0), "closed inclusive range"),
                (quote!(0.0..), "closed inclusive range"),
                (quote!(1e2..=2.0), "scientific notation"),
                (quote!(1E2..=2.0), "scientific notation"),
                (quote!(0.00000000000000000000000000001..=1.0), "at most 28 fractional digits"),
                (quote!(999999999999999999999999999999999999999999.0..=1.0), "invalid decimal"),
                (quote!(-"x"..=1.0), "expected a numeric bound literal"),
                (quote!("x"..=1.0), "expected a numeric bound literal"),
                (quote!(0.0..="x"), "expected a numeric bound literal"),
                (quote!(0.0foo..=1.0), "unexpected literal suffix"),
                (quote!(0.0f32b..=1.0), "unexpected literal suffix `f32b` in float/decimal bound"),
                (quote!(0foo..=1.0), "unexpected literal suffix"),
                (quote!(-0.5foo..=1.0), "unexpected literal suffix"),
                (quote!(-1foo..=1.0), "unexpected literal suffix"),
                (quote!(1u8..=2.0), "integer literal suffix `u8` cannot be used"),
                (quote!(-1u8..=2.0), "integer literal suffix `u8` cannot be used"),
                (quote!(1.0..=5usize), "integer literal suffix `usize` cannot be used"),
            ] {
                let range: ExprRange = syn::parse2(bad).unwrap();
                let err = parse_decimal_or_float_range(&range).err().unwrap().to_string();
                assert!(err.contains(expected_msg), "expected `{expected_msg}` in `{err}`");
            }
        }
    }

    mod expand_boundary_domain {
        use quote::format_ident;

        use super::super::{
            BoundaryDomainArgs, DecimalLit, DecimalScale, Rfc9562Version, expand_boundary_domain,
        };

        fn dscale(n: u32) -> DecimalScale {
            DecimalScale::try_new(n).unwrap()
        }

        fn dlit(mantissa: i128, scale: u32) -> DecimalLit {
            DecimalLit {
                mantissa,
                scale: dscale(scale),
                suffix: None,
                span: proc_macro2::Span::call_site(),
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn expands_float_decimal_and_http_url_domains() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("Bound");
            let f32_ty: syn::Type = syn::parse_quote!(f32);
            let f64_ty: syn::Type = syn::parse_quote!(f64);
            let dec_ty: syn::Type = syn::parse_quote!(Decimal);
            let tuple_ty: syn::Type = syn::parse_quote!((f64,));
            let url_ty: syn::Type = syn::parse_quote!(Url);

            let finite = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::Finite,
                false,
            )
            .unwrap()
            .to_string();
            assert!(finite.contains(":: verin :: Finite"));
            assert!(finite.contains("FiniteError"));
            assert!(finite.contains("struct Bound"));
            #[cfg(feature = "proptest")]
            assert!(finite.contains("float_finite_strategy"));

            let finite_no_prop = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::Finite,
                true,
            )
            .unwrap()
            .to_string();
            assert!(finite_no_prop.contains(":: verin :: Finite"));
            assert!(!finite_no_prop.contains("Arbitrary"));

            let url_no_prop = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &url_ty,
                &BoundaryDomainArgs::HttpUrl,
                true,
            )
            .unwrap()
            .to_string();
            assert!(url_no_prop.contains(":: verin :: HttpUrl"));
            assert!(url_no_prop.contains("parse_http_url"));
            assert!(url_no_prop.contains("fn host_str"));
            assert!(url_no_prop.contains("HttpUrlError :: NotCanonical => Self :: NotCanonical"));
            assert!(!url_no_prop.contains("Arbitrary"));

            let url_with_prop = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &url_ty,
                &BoundaryDomainArgs::HttpUrl,
                false,
            )
            .unwrap()
            .to_string();
            assert!(url_with_prop.contains(":: verin :: HttpUrl"));
            #[cfg(feature = "proptest")]
            assert!(url_with_prop.contains("http_url_strategy"));

            let float_reducible = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(0, 2),
                    max: dlit(150, 2),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_reducible
                    .contains(":: verin :: FloatInRange < 0i64 , 1u64 , 15i64 , 10u64 >")
            );
            assert!(float_reducible.contains("FloatRangeError"));
            assert!(float_reducible.contains("MIN_F64"));
            assert!(float_reducible.contains("MAX_F64"));
            assert!(float_reducible.contains("EFFECTIVE_MIN_F32"));
            assert!(float_reducible.contains("EFFECTIVE_MAX_F32"));
            #[cfg(feature = "proptest")]
            assert!(
                float_reducible
                    .contains("float_range_strategy :: < Self > (0i64 , 1u64 , 15i64 , 10u64)")
            );

            let float_irreducible = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(25, 2),
                    max: dlit(75, 2),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_irreducible
                    .contains(":: verin :: FloatInRange < 25i64 , 100u64 , 75i64 , 100u64 >")
            );

            let float_small_and_reducible = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(5, 2),
                    max: dlit(120, 2),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_small_and_reducible
                    .contains(":: verin :: FloatInRange < 5i64 , 100u64 , 12i64 , 10u64 >")
            );

            let float_int_tens = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(-20, 0),
                    max: dlit(10, 0),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_int_tens
                    .contains(":: verin :: FloatInRange < - 20i64 , 1u64 , 10i64 , 1u64 >")
            );

            let same_suffix = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { suffix: Some(super::super::FloatSuffix::F64), ..dlit(10, 1) },
                    max: DecimalLit { suffix: Some(super::super::FloatSuffix::F64), ..dlit(50, 1) },
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                same_suffix.contains(
                    "assert_float_suffix_carrier :: < f64 , :: core :: primitive :: f64 ,"
                ),
                "{same_suffix}"
            );

            let conflicting_suffix = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f64_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: DecimalLit { suffix: Some(super::super::FloatSuffix::F32), ..dlit(10, 1) },
                    max: DecimalLit { suffix: Some(super::super::FloatSuffix::F64), ..dlit(50, 1) },
                    max_scale: None,
                },
                false,
            )
            .unwrap_err()
            .to_string();
            assert!(
                conflicting_suffix.contains("conflicting float bound suffixes `f32` and `f64`"),
                "{conflicting_suffix}"
            );

            let float_neg_reducible = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f32_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(-250, 2),
                    max: dlit(-10, 2),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                float_neg_reducible
                    .contains(":: verin :: FloatInRange < - 25i64 , 10u64 , - 1i64 , 10u64 >")
            );

            let dec_scale = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &dec_ty,
                &BoundaryDomainArgs::DecimalScaleOnly(dscale(4)),
                false,
            )
            .unwrap()
            .to_string();
            assert!(dec_scale.contains(":: verin :: DecimalMaxScale < 4u32 >"));
            assert!(dec_scale.contains("ScaleExceedsMax"));
            #[cfg(feature = "proptest")]
            assert!(
                dec_scale.contains(
                    "decimal_domain_strategy :: < Self > (- 79228162514264337593543950335i128 , 0u32 , 79228162514264337593543950335i128 , 0u32 , 4u32 ,)"
                )
            );

            let dec_range = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &dec_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(0, 1),
                    max: dlit(1000, 1),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                dec_range.contains(":: verin :: DecimalInRange < 0i128 , 1u32 , 1000i128 , 1u32 >")
            );
            assert!(!dec_range.contains("DecimalMaxScale"));
            #[cfg(feature = "proptest")]
            assert!(dec_range.contains(
                "decimal_domain_strategy :: < Self > (0i128 , 1u32 , 1000i128 , 1u32 , 28u32 ,)"
            ));

            let qual_dec_ty: syn::Type = syn::parse_quote!(::rust_decimal::Decimal);
            let qual_dec_range = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &qual_dec_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(0, 1),
                    max: dlit(1000, 1),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(qual_dec_range.contains("DecimalInRange"));

            let alias_range = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &tuple_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(0, 1),
                    max: dlit(1000, 1),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(alias_range.contains("FloatOrDecimalRange"));

            // Inverted alias range is rejected cleanly.
            let bad_alias = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &tuple_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(20, 1),
                    max: dlit(10, 1),
                    max_scale: None,
                },
                false,
            )
            .unwrap_err()
            .to_string();
            assert!(bad_alias.contains("minimum must be <= maximum"), "{bad_alias}");

            // Alias range with scale exceeding u64 rational denominator falls back to Decimal.
            let wide_alias = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &tuple_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(1, 20),
                    max: dlit(2, 20),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(wide_alias.contains("DecimalInRange"));

            let wide_max_alias = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &tuple_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(0, 0),
                    max: dlit(2, 20),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(wide_max_alias.contains("DecimalInRange"));
            let qself_ty: syn::Type = syn::parse_quote!(<u8 as Trait>::Decimal);
            assert!(!super::super::is_bare_decimal_type(&qself_ty));

            // Alias range exceeding 96-bit mantissa fails decimal mantissa check cleanly.
            let huge_mant = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &tuple_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(0, 0),
                    max: dlit(1_i128 << 100, 0),
                    max_scale: None,
                },
                false,
            )
            .unwrap_err()
            .to_string();
            assert!(huge_mant.contains("96-bit"), "{huge_mant}");

            let dec_both = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &dec_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(1, 2),
                    max: dlit(99_999_999, 2),
                    max_scale: Some(dscale(2)),
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(
                dec_both.contains(
                    ":: verin :: And < :: verin :: DecimalInRange < 1i128 , 2u32 , 99999999i128 , 2u32 > , :: verin :: DecimalMaxScale < 2u32 > >"
                )
            );
            assert!(
                dec_both.contains(
                    "DecimalRangeScaleGate < 1i128 , 2u32 , 99999999i128 , 2u32 , 2u32 >"
                )
            );
            assert!(dec_both.contains("BelowMin"));
            assert!(dec_both.contains("AboveMax"));
            assert!(dec_both.contains("ScaleExceedsMax"));

            let uuid_ty: syn::Type = syn::parse_quote!(Uuid);
            let uuid_out = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &uuid_ty,
                &BoundaryDomainArgs::UuidVersion(Rfc9562Version::V7),
                false,
            )
            .unwrap()
            .to_string();
            assert!(uuid_out.contains("UuidVersion < 7u8 >"));
            assert!(uuid_out.contains("UuidVersionGate < 7u8 >"));
            assert!(uuid_out.contains("parse_uuid_version :: < 7u8 >"));
            assert!(uuid_out.contains("InvalidVariant"));
            assert!(uuid_out.contains("WrongVersion"));
        }

        #[test]
        fn rejects_scale_on_floats_and_unrepresentable_float_rationals() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("BadBound");
            let f64_ty: syn::Type = syn::parse_quote!(f64);
            let f32_ty: syn::Type = syn::parse_quote!(f32);

            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalScaleOnly(dscale(2)),
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(0, 1),
                        max: dlit(10, 1),
                        max_scale: Some(dscale(2)),
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(i128::from(i64::MAX) + 1, 0),
                        max: dlit(i128::from(i64::MAX) + 2, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(0, 1),
                        max: dlit(i128::from(i64::MAX) + 2, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(1, 20),
                        max: dlit(10, 1),
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            let f32_ty: syn::Type = syn::parse_quote!(f32);
            let gated_f32 = expand_boundary_domain(
                &vis,
                &name,
                &[],
                &f32_ty,
                &BoundaryDomainArgs::DecimalRange {
                    min: dlit(1, 1),
                    max: dlit(1, 1),
                    max_scale: None,
                },
                false,
            )
            .unwrap()
            .to_string();
            assert!(gated_f32.contains("FloatCarrierRangeGate < f32"));
        }

        #[test]
        fn rejects_reversed_decimal_ranges() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("RevDec");
            let dec_ty: syn::Type = syn::parse_quote!(Decimal);
            for (min, max) in [
                (dlit(100, 2), dlit(0, 2)),
                (dlit(51, 2), dlit(5, 1)),
                (dlit(5, 1), dlit(49, 2)),
                (dlit(-10, 1), dlit(-20, 1)),
                (dlit(-12, 1), dlit(-150, 2)),
            ] {
                let err = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange { min, max, max_scale: Some(dscale(2)) },
                    false,
                )
                .unwrap_err();
                assert!(err.to_string().contains("decimal range minimum must be <= maximum"));
            }
            for (min, max) in [
                (dlit(50, 2), dlit(5, 1)),
                (dlit(5, 1), dlit(50, 2)),
                (dlit(-150, 2), dlit(-12, 1)),
            ] {
                assert!(
                    expand_boundary_domain(
                        &vis,
                        &name,
                        &[],
                        &dec_ty,
                        &BoundaryDomainArgs::DecimalRange { min, max, max_scale: Some(dscale(2)) },
                        false,
                    )
                    .is_ok()
                );
            }
        }

        #[test]
        fn rejects_decimal_mantissas_exceeding_96_bits() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("HugeDec");
            let dec_ty: syn::Type = syn::parse_quote!(Decimal);
            let over_96 = 1_i128 << 96;
            let exact_96 = over_96 - 1;
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(-exact_96, 0),
                        max: dlit(exact_96, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_ok()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(-over_96, 0),
                        max: dlit(1, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(0, 0),
                        max: dlit(over_96, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
        }

        #[test]
        fn rejects_inverted_float_ranges_and_accepts_equal_or_ordered_scales() {
            let vis: syn::Visibility = syn::parse_quote!(pub);
            let name = format_ident!("FloatOrder");
            let f64_ty: syn::Type = syn::parse_quote!(f64);

            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(5, 1),
                        max: dlit(50, 2),
                        max_scale: None,
                    },
                    false,
                )
                .is_ok()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(3, 1),
                        max: dlit(25, 2),
                        max_scale: None,
                    },
                    false,
                )
                .is_err()
            );
            assert!(
                expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(25, 2),
                        max: dlit(3, 1),
                        max_scale: None,
                    },
                    false,
                )
                .is_ok()
            );
        }
    }

    mod date_range_domain {
        use quote::quote;

        use crate::domain::expand;

        #[test]
        fn expands_in_range_at_least_at_most_and_singleton_date_domains() {
            for (attr, expected, forbidden) in [
                (
                    quote!(2025 - 01 - 01..=2025 - 12 - 31),
                    &[
                        "DateInRange < 739252i32 , 739616i32 >",
                        "DateRangeGate < 739252i32 , 739616i32 >",
                        "__VERIN_MAX_CARDINALITY : :: core :: option :: Option < :: core :: primitive :: u128 > = :: core :: option :: Option :: Some (365u128)",
                        "parse_canonical_naive_date",
                        "WireInjective",
                        "NonNullWire",
                    ][..],
                    &[][..],
                ),
                (
                    quote!(2025 - 01 - 01..),
                    &[
                        "DateAtLeast < 739252i32 >",
                        "DateBoundGate < 739252i32 >",
                        "parse_canonical_naive_date",
                    ][..],
                    &["__VERIN_MAX_CARDINALITY"][..],
                ),
                (
                    quote!(..=2025 - 12 - 31),
                    &[
                        "DateAtMost < 739616i32 >",
                        "DateBoundGate < 739616i32 >",
                        "parse_canonical_naive_date",
                    ][..],
                    &["__VERIN_MAX_CARDINALITY"][..],
                ),
                (
                    quote!(2025 - 06 - 15..=2025 - 06 - 15),
                    &[
                        "DateInRange < 739417i32 , 739417i32 >",
                        "__VERIN_MAX_CARDINALITY : :: core :: option :: Option < :: core :: primitive :: u128 > = :: core :: option :: Option :: Some (1u128)",
                    ][..],
                    &[][..],
                ),
            ] {
                let item = quote!(
                    pub struct Day(chrono::NaiveDate);
                );
                let out = expand(attr, item).unwrap();
                assert!(
                    crate::syntax_errors(&out).is_empty(),
                    "syntax error in date domain expansion"
                );
                let text = out.to_string();
                for needle in expected {
                    assert!(text.contains(needle), "missing {needle:?} in {text}");
                }
                for needle in forbidden {
                    assert!(!text.contains(needle), "unexpected {needle:?} in {text}");
                }
            }
        }

        #[test]
        fn rejects_duplicate_mixed_and_invalid_date_domain_clauses() {
            let item = quote!(
                pub struct Day(chrono::NaiveDate);
            );
            for (bad, expected) in [
                (
                    quote!(2025 - 12 - 31..=2025 - 01 - 01),
                    "date range minimum must be less than or equal to maximum",
                ),
                (quote!(2025 - 02 - 29..=2025 - 12 - 31), "invalid Gregorian date `2025-02-29`"),
                (quote!(-0001 - 02 - 29..=2025 - 12 - 31), "invalid Gregorian date `-0001-02-29`"),
                (quote!(+10001-02-29..=20000-01-01), "invalid Gregorian date `+10001-02-29`"),
                (
                    quote!(..=+262143-01-01),
                    "date `+262143-01-01` is outside chrono::NaiveDate range",
                ),
                (
                    quote!(2025 - 01 - 01..2025 - 12 - 31),
                    "use inclusive `..=` date ranges like `2025-01-01..=2035-12-31`",
                ),
                (
                    quote!(2025 - 01 - 01..=2025 - 12 - 31, 2026 - 01 - 01..=2026 - 12 - 31),
                    "duplicate range constraint in `#[verin::domain]`",
                ),
                (
                    quote!(2025 - 01 - 01..=2025 - 12 - 31, http_url),
                    "cannot mix incompatible boundary clauses in one `#[verin::domain]`",
                ),
                (
                    quote!(2025 - 01 - 01..=2025 - 12 - 31, error_copy),
                    "unsupported modifier clause on boundary `#[verin::domain]`",
                ),
                (
                    quote!(2025 - 01 - 01..=2025 - 12 - 31, widens_to(u64)),
                    "unsupported modifier clause on boundary `#[verin::domain]`",
                ),
                (
                    quote!(2025 - 01 - 01..=2025 - 12 - 31, const_param(u32)),
                    "`const_param` requires a numeric domain",
                ),
            ] {
                let err = expand(bad.clone(), item.clone()).unwrap_err().to_string();
                assert_eq!(err, expected, "unexpected error for `{bad}`");
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod rfc9562_version {
        pub mod from_clause {
            use proptest::prelude::*;

            use super::super::super::Rfc9562Version;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn roundtrips_valid_clauses_and_rejects_unknown_suffixes(
                    v in any::<Rfc9562Version>(),
                    bad in proptest::string::string_regex("[a-z0-9_]{0,12}")
                        .expect("valid pattern"),
                ) {
                    let mut clause = format!("uuid_v{}", v.as_u8());
                    prop_assert_eq!(Rfc9562Version::from_clause(&clause), Some(v));
                    if !matches!(
                        bad.as_str(),
                        "uuid_v1" | "uuid_v3" | "uuid_v4" | "uuid_v5" | "uuid_v6" | "uuid_v7" | "uuid_v8"
                    ) {
                        prop_assert_eq!(Rfc9562Version::from_clause(&bad), None);
                    }
                    if !bad.is_empty() {
                        clause.push_str(&bad);
                        prop_assert_eq!(Rfc9562Version::from_clause(&clause), None);
                    }
                }
            }
        }

        pub mod as_u8 {
            use proptest::prelude::*;

            use super::super::super::Rfc9562Version;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn yields_distinct_valid_rfc9562_nibbles(
                    va in any::<Rfc9562Version>(),
                    vb in any::<Rfc9562Version>(),
                ) {
                    let a = va.as_u8();
                    let b = vb.as_u8();
                    prop_assert!(matches!(a, 1 | 3 | 4 | 5 | 6 | 7 | 8));
                    prop_assert_eq!(a == b, va == vb);
                }
            }
        }
    }
    mod looks_like_float_or_decimal_range {
        use proptest::prelude::*;
        use quote::quote;
        use syn::ExprRange;

        use super::super::looks_like_float_or_decimal_range;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn detects_any_float_endpoint_and_rejects_int_ranges(
                a in 0u32..500u32,
                b in 0u32..500u32,
            ) {
                let fa = syn::LitFloat::new(&format!("{a}.5"), proc_macro2::Span::call_site());
                let fb = syn::LitFloat::new(&format!("{b}.5"), proc_macro2::Span::call_site());
                let ua = syn::LitInt::new(&format!("{a}f64"), proc_macro2::Span::call_site());
                let ub = syn::LitInt::new(&format!("{b}f32"), proc_macro2::Span::call_site());
                let r_pos: ExprRange = syn::parse2(quote!(#fa..=#fb)).unwrap();
                let r_neg: ExprRange = syn::parse2(quote!(-#fa..=#b)).unwrap();
                let r_end: ExprRange = syn::parse2(quote!(-#a..=#fb)).unwrap();
                let r_at_most: ExprRange = syn::parse2(quote!(..=-#fb)).unwrap();
                let r_undotted_pos: ExprRange = syn::parse2(quote!(#ua..=#b)).unwrap();
                let r_undotted_neg: ExprRange = syn::parse2(quote!(-#ub..=#b)).unwrap();
                let r_int: ExprRange = syn::parse2(quote!(#a..=#b)).unwrap();
                let r_unbounded: ExprRange = syn::parse2(quote!(..)).unwrap();

                prop_assert!(looks_like_float_or_decimal_range(&r_pos));
                prop_assert!(looks_like_float_or_decimal_range(&r_neg));
                prop_assert!(looks_like_float_or_decimal_range(&r_end));
                prop_assert!(looks_like_float_or_decimal_range(&r_at_most));
                prop_assert!(looks_like_float_or_decimal_range(&r_undotted_pos));
                prop_assert!(looks_like_float_or_decimal_range(&r_undotted_neg));
                prop_assert!(!looks_like_float_or_decimal_range(&r_int));
                prop_assert!(!looks_like_float_or_decimal_range(&r_unbounded));
            }
        }
    }

    mod parse_decimal_or_float_range {
        use proptest::prelude::*;
        use quote::quote;
        use syn::ExprRange;

        use super::super::parse_decimal_or_float_range;

        #[test]
        fn parses_exact_mantissa_scale_and_rejects_malformed_ranges() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(0i64..500i64, 0i64..500i64, 0u32..99u32), |(a, b, frac)| {
                let fa =
                    syn::LitFloat::new(&format!("{a}.{frac:02}"), proc_macro2::Span::call_site());
                let fb =
                    syn::LitFloat::new(&format!("{b}.{frac:02}"), proc_macro2::Span::call_site());
                let r_pos: ExprRange = syn::parse2(quote!(#fa..=#fb)).unwrap();
                let (lo, hi) = parse_decimal_or_float_range(&r_pos).unwrap();
                prop_assert_eq!(lo.mantissa, i128::from(a) * 100 + i128::from(frac));
                prop_assert_eq!(*lo.scale.as_inner(), 2);
                prop_assert_eq!(hi.mantissa, i128::from(b) * 100 + i128::from(frac));
                prop_assert_eq!(*hi.scale.as_inner(), 2);

                let la = proc_macro2::Literal::i64_unsuffixed(a);
                let lb = proc_macro2::Literal::i64_unsuffixed(b);
                let r_neg: ExprRange = syn::parse2(quote!(-#fa..=#lb)).unwrap();
                let (nlo, nhi) = parse_decimal_or_float_range(&r_neg).unwrap();
                prop_assert_eq!(nlo.mantissa, -(i128::from(a) * 100 + i128::from(frac)));
                prop_assert_eq!(*nlo.scale.as_inner(), 2);
                prop_assert_eq!(nhi.mantissa, i128::from(b));
                prop_assert_eq!(*nhi.scale.as_inner(), 0);

                let r_neg_int: ExprRange = syn::parse2(quote!(-#la..=#fb)).unwrap();
                let (ilo, ihi) = parse_decimal_or_float_range(&r_neg_int).unwrap();
                prop_assert_eq!(ilo.mantissa, -i128::from(a));
                prop_assert_eq!(*ilo.scale.as_inner(), 0);
                prop_assert_eq!(ihi.mantissa, i128::from(b) * 100 + i128::from(frac));
                prop_assert_eq!(*ihi.scale.as_inner(), 2);

                let ua = syn::LitInt::new(&format!("{a}f64"), proc_macro2::Span::call_site());
                let ub = syn::LitInt::new(&format!("{b}f32"), proc_macro2::Span::call_site());
                let r_undotted: ExprRange = syn::parse2(quote!(-#ua..=#ub)).unwrap();
                let (u_lo, u_hi) = parse_decimal_or_float_range(&r_undotted).unwrap();
                prop_assert_eq!(u_lo.mantissa, -i128::from(a));
                prop_assert_eq!(*u_lo.scale.as_inner(), 0);
                prop_assert_eq!(u_hi.mantissa, i128::from(b));
                prop_assert_eq!(*u_hi.scale.as_inner(), 0);

                for tokens in [quote!(#fa..#fb), quote!(..=#fb), quote!(#fa..)] {
                    let range = syn::parse2(tokens).unwrap();
                    let err = parse_decimal_or_float_range(&range).err().unwrap();
                    prop_assert!(err.to_string().contains("closed inclusive range"));
                }
                let exponent = syn::parse_str(&format!("{a}e{frac}..={b}.0")).unwrap();
                let err = parse_decimal_or_float_range(&exponent).err().unwrap();
                prop_assert!(err.to_string().contains("scientific notation"));
                Ok(())
            })
            .unwrap();
        }
    }

    mod expand_boundary_domain {
        use proptest::prelude::*;
        use quote::{format_ident, quote};

        use super::super::{
            BoundaryDomainArgs, DecimalLit, DecimalScale, Rfc9562Version, expand_boundary_domain,
        };

        fn dscale(n: u32) -> DecimalScale {
            DecimalScale::try_new(n).unwrap()
        }

        fn dlit(mantissa: i128, scale: u32) -> DecimalLit {
            DecimalLit {
                mantissa,
                scale: dscale(scale),
                suffix: None,
                span: proc_macro2::Span::call_site(),
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            #[allow(clippy::too_many_lines)]
            fn expands_all_boundary_variants_and_rejects_invalid_combinations(
                suffix in 1u32..500u32,
                scale_ref in any::<DecimalScale>(),
                version in any::<Rfc9562Version>(),
                lo in -100i128..=100i128,
                span in 0i128..=100i128,
            ) {
                let hi = lo + span;
                let scale = *scale_ref.as_inner();
                let vis: syn::Visibility = syn::parse_quote!(pub);
                let name = format_ident!("Bound{suffix}");
                let f32_ty: syn::Type = syn::parse_quote!(f32);
                let f64_ty: syn::Type = syn::parse_quote!(f64);
                let dec_ty: syn::Type = syn::parse_quote!(Decimal);
                let tuple_ty: syn::Type = syn::parse_quote!((f64,));
                let url_ty: syn::Type = syn::parse_quote!(Url);

                let struct_sig = format!("struct {name}");

                let finite = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::Finite,
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(finite.contains(":: verin :: Finite"));
                prop_assert!(finite.contains("FiniteError"));
                prop_assert!(finite.contains(&struct_sig));
                #[cfg(feature = "proptest")]
                prop_assert!(finite.contains("float_finite_strategy"));

                let url_no_prop = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &url_ty,
                    &BoundaryDomainArgs::HttpUrl,
                    true,
                )
                .unwrap()
                .to_string();
                prop_assert!(url_no_prop.contains(":: verin :: HttpUrl"));
                prop_assert!(url_no_prop.contains("parse_http_url"));
                prop_assert!(url_no_prop.contains("fn host_str"));
                prop_assert!(
                    url_no_prop.contains("HttpUrlError :: NotCanonical => Self :: NotCanonical")
                );
                prop_assert!(!url_no_prop.contains("Arbitrary"));

                let url_with_prop = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &url_ty,
                    &BoundaryDomainArgs::HttpUrl,
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(url_with_prop.contains(":: verin :: HttpUrl"));
                #[cfg(feature = "proptest")]
                prop_assert!(url_with_prop.contains("http_url_strategy"));

                let float_dyn = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(lo * 10, 1),
                        max: dlit(hi * 10 + 5, 1),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                let lo_i64 = i64::try_from(lo).unwrap();
                let hi_i64 = i64::try_from(hi * 10 + 5).unwrap();
                let expected_dyn =
                    quote!(::verin::FloatInRange<#lo_i64, 1u64, #hi_i64, 10u64>).to_string();
                prop_assert!(float_dyn.contains(&expected_dyn));
                prop_assert!(float_dyn.contains("FloatRangeError"));
                prop_assert!(float_dyn.contains("MIN_F64"));
                prop_assert!(float_dyn.contains("MAX_F64"));
                prop_assert!(float_dyn.contains("EFFECTIVE_MIN_F32"));
                prop_assert!(float_dyn.contains("EFFECTIVE_MAX_F32"));
                #[cfg(feature = "proptest")]
                prop_assert!(float_dyn.contains("float_range_strategy"));

                let float_reducible = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(0, 2),
                        max: dlit(150, 2),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_reducible
                        .contains(":: verin :: FloatInRange < 0i64 , 1u64 , 15i64 , 10u64 >")
                );

                let float_small_and_reducible = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(5, 2),
                        max: dlit(120, 2),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_small_and_reducible
                        .contains(":: verin :: FloatInRange < 5i64 , 100u64 , 12i64 , 10u64 >")
                );

                let float_irreducible = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(25, 2),
                        max: dlit(75, 2),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_irreducible
                        .contains(":: verin :: FloatInRange < 25i64 , 100u64 , 75i64 , 100u64 >")
                );

                let float_int_tens = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(-20, 0),
                        max: dlit(10, 0),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_int_tens
                        .contains(":: verin :: FloatInRange < - 20i64 , 1u64 , 10i64 , 1u64 >")
                );

                let float_neg_reducible = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(-250, 2),
                        max: dlit(-10, 2),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(
                    float_neg_reducible
                        .contains(":: verin :: FloatInRange < - 25i64 , 10u64 , - 1i64 , 10u64 >")
                );

                let dec_scale = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalScaleOnly(scale_ref),
                    false,
                )
                .unwrap()
                .to_string();
                let expected_scale_pred = quote!(::verin::DecimalMaxScale<#scale>).to_string();
                prop_assert!(dec_scale.contains(&expected_scale_pred));
                prop_assert!(dec_scale.contains("ScaleExceedsMax"));
                #[cfg(feature = "proptest")]
                {
                    let expected_scale_arb = format!(
                        "decimal_domain_strategy :: < Self > (- 79228162514264337593543950335i128 , 0u32 , 79228162514264337593543950335i128 , 0u32 , {scale}u32 ,)"
                    );
                    prop_assert!(dec_scale.contains(&expected_scale_arb));
                }

                let dec_both = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(lo, 0),
                        max: dlit(hi, 0),
                        max_scale: Some(scale_ref),
                    },
                    false,
                )
                .unwrap()
                .to_string();
                let rp = quote!(::verin::DecimalInRange<#lo, 0u32, #hi, 0u32>);
                let sp = quote!(::verin::DecimalMaxScale<#scale>);
                let expected_both_pred = quote!(::verin::And<#rp, #sp>).to_string();
                let expected_range_scale_gate =
                    quote!(DecimalRangeScaleGate<#lo, 0u32, #hi, 0u32, #scale>).to_string();
                prop_assert!(dec_both.contains(&expected_both_pred));
                prop_assert!(dec_both.contains(&expected_range_scale_gate));
                prop_assert!(dec_both.contains("BelowMin"));
                prop_assert!(dec_both.contains("AboveMax"));
                prop_assert!(dec_both.contains("ScaleExceedsMax"));

                let dec_direct = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(lo, 0),
                        max: dlit(hi, 0),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                let expected_dec_pred =
                    quote!(::verin::DecimalInRange<#lo, 0u32, #hi, 0u32>).to_string();
                prop_assert!(dec_direct.contains(&expected_dec_pred));
                prop_assert!(!dec_direct.contains("DecimalMaxScale"));

                let alias_tuple = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &tuple_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(lo, 0),
                        max: dlit(hi, 0),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(alias_tuple.contains("FloatOrDecimalRange"));

                let err_float_scale_only = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalScaleOnly(scale_ref),
                    false,
                )
                .is_err();
                prop_assert!(err_float_scale_only);

                let err_float_with_scale = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(lo, 0),
                        max: dlit(hi, 0),
                        max_scale: Some(scale_ref),
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_float_with_scale);

                let err_min_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(i128::from(i64::MAX) + 1, 0),
                        max: dlit(i128::from(i64::MAX) + 2, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_min_overflow);

                let err_max_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(0, 0),
                        max: dlit(i128::from(i64::MAX) + 2, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_max_overflow);

                let err_den_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(1, 20),
                        max: dlit(1, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_den_overflow);
                let gated_f32 = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f32_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(1, 1),
                        max: dlit(1, 1),
                        max_scale: None,
                    },
                    false,
                )
                .unwrap()
                .to_string();
                prop_assert!(gated_f32.contains("FloatCarrierRangeGate < f32"));

                let over_96 = 1_i128 << 96;
                let err_dec_min_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(-over_96, 0),
                        max: dlit(hi, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_dec_min_overflow);
                let err_dec_max_overflow = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(lo, 0),
                        max: dlit(over_96, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_dec_max_overflow);

                let ok_float_eq = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(5, 1),
                        max: dlit(50, 2),
                        max_scale: None,
                    },
                    false,
                )
                .is_ok();
                prop_assert!(ok_float_eq);

                let ok_float_cross_scale = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(25, 2),
                        max: dlit(3, 1),
                        max_scale: None,
                    },
                    false,
                )
                .is_ok();
                prop_assert!(ok_float_cross_scale);

                let err_float_inverted = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &f64_ty,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(3, 1),
                        max: dlit(25, 2),
                        max_scale: None,
                    },
                    false,
                )
                .is_err();
                prop_assert!(err_float_inverted);

                let dec_ty_exact: syn::Type = syn::parse_quote!(Decimal);
                let exact_96 = (1_i128 << 96) - 1;
                let ok_dec_max_mantissa = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &dec_ty_exact,
                    &BoundaryDomainArgs::DecimalRange {
                        min: dlit(-exact_96, 0),
                        max: dlit(exact_96, 0),
                        max_scale: None,
                    },
                    false,
                )
                .is_ok();
                prop_assert!(ok_dec_max_mantissa);

                let uuid_ty: syn::Type = syn::parse_quote!(Uuid);
                let uuid_out = expand_boundary_domain(
                    &vis,
                    &name,
                    &[],
                    &uuid_ty,
                    &BoundaryDomainArgs::UuidVersion(version),
                    false,
                )
                .unwrap()
                .to_string();
                let v = version.as_u8();
                let expected_ver = format!("UuidVersion < {v}u8 >");
                let expected_parse = format!("parse_uuid_version :: < {v}u8 >");
                prop_assert!(uuid_out.contains(&expected_ver));
                prop_assert!(uuid_out.contains(&expected_parse));
            }
        }
    }
}

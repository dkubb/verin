//! `schemars` JSON Schema / `OpenAPI` adapter derived directly from
//! [`crate::Schema`].

extern crate std;

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::any::TypeId;
use std::cell::RefCell;

pub use ::schemars;
use schemars::Schema as JsonSchemaVal;
pub use schemars::SchemaGenerator as SchemarsGenerator;
use serde_json::{Map, Value};

use crate::algebra::{PredicateSchema, Schema, StrSchemaOf};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use crate::primitive::total_map::VerusClosedSet;
use crate::primitive::{ClosedSet, MapCarrier, SeqCarrier, StrRule, TotalMap};

/// Step a non-zero finite `f64` down by one ULP toward `-∞` (MSRV 1.85.0 safe).
fn f64_step_down_nonzero(x: f64) -> f64 {
    let bits = x.to_bits();
    if x > 0.0 { f64::from_bits(bits - 1) } else { f64::from_bits(bits + 1) }
}

/// Step a non-zero finite `f64` up by one ULP toward `+∞` (MSRV 1.85.0 safe).
fn f64_step_up_nonzero(x: f64) -> f64 {
    let bits = x.to_bits();
    if x > 0.0 { f64::from_bits(bits + 1) } else { f64::from_bits(bits - 1) }
}

/// Compare a serialized finite scientific-notation JSON number (`|f| >= 2^63`,
/// same sign as `target`) against `target` using exact `u128` integer
/// arithmetic, avoiding binary `f64` round-trip cancellation.
fn compare_large_json_decimal(token: &str, target: i128) -> core::cmp::Ordering {
    let body = token.strip_prefix('-').unwrap_or(token);
    let (mantissa, exp_str) = body.split_once('e').unwrap_or((body, "0"));
    let (whole, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits = 0_u128;
    for b in whole.bytes().chain(frac.bytes()) {
        digits = digits * 10 + u128::from(b - b'0');
    }
    let exp = exp_str.trim_start_matches('+').parse::<u32>().unwrap_or(0);
    let frac_len = u32::try_from(frac.len()).unwrap_or(0);
    let mag = digits * 10_u128.pow(exp - frac_len);
    let target_mag = target.unsigned_abs();
    if target < 0 { target_mag.cmp(&mag) } else { mag.cmp(&target_mag) }
}

/// Encode an `i128` bound into a JSON number without losing precision across
/// `i64::MIN..=u64::MAX` (`i8..=i64`, `u8..=u64`, `isize`, `usize`). Values
/// outside that range fall back to IEEE-754 `f64` stepped **outward** (`-∞`
/// for `minimum`, `+∞` for `maximum`) until the exact decimal value of the
/// emitted JSON token encloses `v`, guaranteeing no valid serialized `i128`
/// value is ever rejected by exact-decimal JSON Schema validators.
#[allow(clippy::cast_precision_loss)]
fn i128_to_json_bound(v: i128, round_up: bool) -> Value {
    if let Ok(n) = i64::try_from(v) {
        Value::from(n)
    } else if let Ok(n) = u64::try_from(v) {
        Value::from(n)
    } else {
        let mut f = v as f64;
        loop {
            let val = Value::from(f);
            let ord = compare_large_json_decimal(&val.to_string(), v);
            if !round_up && ord.is_gt() {
                f = f64_step_down_nonzero(f);
            } else if round_up && ord.is_lt() {
                f = f64_step_up_nonzero(f);
            } else {
                return val;
            }
        }
    }
}

/// Compute a globally unique `schemars` schema ID for `T` by combining its
/// diagnostic type name with its Rust [`core::any::TypeId`], preventing `$defs`
/// collisions between identically named block-local models, vectors, and maps
/// while keeping clean `schema_name()` keys in non-colliding schemas.
#[must_use]
pub fn type_schema_id<T: 'static>() -> Cow<'static, str> {
    Cow::Owned(alloc::format!("{}#{:?}", core::any::type_name::<T>(), core::any::TypeId::of::<T>()))
}

/// Sanitize a Rust type name into an `OpenAPI` 3.0.4 component-key-safe token
/// matching `^[A-Za-z0-9._-]+$`, collapsing runs of disallowed characters to a
/// single `_` and falling back to `"_"` when no allowed characters appear.
fn sanitize_schema_name_str(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut pending_sep = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_' {
            if pending_sep && !out.is_empty() {
                out.push('_');
            }
            pending_sep = false;
            out.push(ch);
        } else {
            pending_sep = true;
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    out
}

/// Return an `OpenAPI` 3.0.4 component-key-safe name for `T` derived from
/// [`core::any::type_name`].
#[doc(hidden)]
#[must_use]
pub fn sanitize_schema_type_name<T: ?Sized>() -> String {
    sanitize_schema_name_str(core::any::type_name::<T>())
}

#[derive(Debug, PartialEq, Eq)]
enum JsonDecimal {
    NotNumber,
    OutOfRange,
    Int(i128),
    Between { floor: i128, ceil: i128 },
}

fn parse_unsigned_digits(digits: &[u8]) -> Option<u128> {
    let mut acc = 0_u128;
    for &b in digits {
        acc = acc.checked_mul(10)?.checked_add(u128::from(b - b'0'))?;
    }
    Some(acc)
}

fn signed_i128(neg: bool, mag: u128) -> Option<i128> {
    if neg {
        if mag == 1_u128 << 127 { Some(i128::MIN) } else { i128::try_from(mag).ok().map(|v| -v) }
    } else {
        i128::try_from(mag).ok()
    }
}

fn parse_decimal_str(token: &str) -> JsonDecimal {
    let neg = token.starts_with('-');
    let body = token.strip_prefix('-').unwrap_or(token);
    let (mantissa, exp_str) = body.split_once('e').unwrap_or((body, "0"));
    let (whole, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits: Vec<u8> = whole.bytes().chain(frac.bytes()).collect();
    let mut exp = exp_str.parse::<i32>().unwrap_or(0) - i32::try_from(frac.len()).unwrap_or(0);
    while digits.last() == Some(&b'0') {
        let _ = digits.pop();
        exp += 1;
    }
    let lead = digits.iter().take_while(|&&b| b == b'0').count();
    let digits = &digits[lead..];
    if digits.is_empty() {
        return JsonDecimal::Int(0);
    }
    if exp >= 0 {
        let Some(mut mag) = parse_unsigned_digits(digits) else {
            return JsonDecimal::OutOfRange;
        };
        for _ in 0..exp {
            let Some(next) = mag.checked_mul(10) else {
                return JsonDecimal::OutOfRange;
            };
            mag = next;
        }
        return match signed_i128(neg, mag) {
            Some(n) => JsonDecimal::Int(n),
            None => JsonDecimal::OutOfRange,
        };
    }
    let frac_digits = exp.unsigned_abs() as usize;
    let int_slice =
        if frac_digits >= digits.len() { &[][..] } else { &digits[..digits.len() - frac_digits] };
    let Some(mag) = parse_unsigned_digits(int_slice) else {
        return JsonDecimal::OutOfRange;
    };
    let Some(trunc) = signed_i128(neg, mag) else {
        return JsonDecimal::OutOfRange;
    };
    let (floor, ceil) = if neg {
        let Some(f) = trunc.checked_sub(1) else {
            return JsonDecimal::OutOfRange;
        };
        (f, trunc)
    } else {
        let Some(c) = trunc.checked_add(1) else {
            return JsonDecimal::OutOfRange;
        };
        (trunc, c)
    };
    JsonDecimal::Between { floor, ceil }
}

fn parse_json_decimal(v: &Value) -> JsonDecimal {
    if let Some(n) = v.as_i64() {
        return JsonDecimal::Int(i128::from(n));
    }
    if let Some(n) = v.as_u64() {
        return JsonDecimal::Int(i128::from(n));
    }
    if !v.is_number() {
        return JsonDecimal::NotNumber;
    }
    parse_decimal_str(&v.to_string())
}

fn json_u64_len(v: &Value) -> Option<u64> {
    match parse_json_decimal(v) {
        JsonDecimal::Int(n) => u64::try_from(n).ok(),
        _ => None,
    }
}

fn digit_char(d: u128) -> char {
    #[allow(clippy::cast_possible_truncation)]
    {
        (b'0' + d as u8) as char
    }
}

fn push_unsigned_range_regex(mut cur: u128, hi: u128, out: &mut Vec<String>) {
    while cur <= hi {
        let mut pow: u128 = 1;
        let mut wildcards: usize = 0;
        if cur > 0 {
            while cur.is_multiple_of(pow * 10) && cur + (pow * 10 - 1) <= hi {
                pow *= 10;
                wildcards += 1;
            }
        }
        let d_lo = (cur / pow) % 10;
        let mut d_hi = d_lo;
        while d_hi < 9 && cur + (d_hi - d_lo + 2) * pow - 1 <= hi {
            d_hi += 1;
        }
        let mut part = String::new();
        let prefix = cur / (pow * 10);
        if prefix > 0 {
            part.push_str(&prefix.to_string());
        }
        if d_lo == d_hi {
            part.push(digit_char(d_lo));
        } else {
            part.push('[');
            part.push(digit_char(d_lo));
            part.push('-');
            part.push(digit_char(d_hi));
            part.push(']');
        }
        if wildcards == 1 {
            part.push_str("[0-9]");
        } else if wildcards > 1 {
            part.push_str("[0-9]{");
            part.push_str(&wildcards.to_string());
            part.push('}');
        }
        out.push(part);
        cur += (d_hi - d_lo + 1) * pow;
    }
}

fn push_unsigned_ge_regex(lo: u128, out: &mut Vec<String>) {
    let s = lo.to_string();
    let bytes = s.as_bytes();
    let len = bytes.len();
    for (i, &b) in bytes.iter().enumerate() {
        let d = b - b'0';
        let start = if i + 1 == len { d } else { d + 1 };
        if start > 9 {
            continue;
        }
        let mut part = String::from(&s[..i]);
        if start == 9 {
            part.push('9');
        } else {
            part.push('[');
            part.push((b'0' + start) as char);
            part.push_str("-9]");
        }
        let rem = len - 1 - i;
        if rem == 1 {
            part.push_str("[0-9]");
        } else if rem > 1 {
            part.push_str("[0-9]{");
            part.push_str(&rem.to_string());
            part.push('}');
        }
        out.push(part);
    }
    if len == 1 {
        out.push(String::from("[1-9][0-9]+"));
    } else {
        out.push(alloc::format!("[1-9][0-9]{{{len},}}"));
    }
}

fn int_range_regex(lo: i128, hi: i128) -> String {
    if hi < 0 {
        let mut neg_parts = Vec::new();
        push_unsigned_range_regex(hi.unsigned_abs(), lo.unsigned_abs(), &mut neg_parts);
        return alloc::format!("^-(?:{})$", neg_parts.join("|"));
    }
    let mut parts = Vec::new();
    if lo < 0 {
        let mut neg_parts = Vec::new();
        push_unsigned_range_regex(1, lo.unsigned_abs(), &mut neg_parts);
        parts.push(alloc::format!("-(?:{})", neg_parts.join("|")));
        push_unsigned_range_regex(0, hi.unsigned_abs(), &mut parts);
    } else {
        push_unsigned_range_regex(lo.unsigned_abs(), hi.unsigned_abs(), &mut parts);
    }
    alloc::format!("^(?:{})$", parts.join("|"))
}

fn int_ge_regex(lo: i128) -> String {
    if lo == 0 {
        return String::from("^(0|[1-9][0-9]*)$");
    }
    if lo == 1 {
        return String::from("^[1-9][0-9]*$");
    }
    if lo > 1 {
        let mut parts = Vec::new();
        push_unsigned_ge_regex(lo.unsigned_abs(), &mut parts);
        return alloc::format!("^(?:{})$", parts.join("|"));
    }
    let mut neg_parts = Vec::new();
    push_unsigned_range_regex(1, lo.unsigned_abs(), &mut neg_parts);
    alloc::format!("^(?:-(?:{})|0|[1-9][0-9]*)$", neg_parts.join("|"))
}

fn int_le_regex(hi: i128) -> String {
    if hi == 0 {
        return String::from("^(0|-[1-9][0-9]*)$");
    }
    if hi == -1 {
        return String::from("^-[1-9][0-9]*$");
    }
    if hi < -1 {
        let mut neg_parts = Vec::new();
        push_unsigned_ge_regex(hi.unsigned_abs(), &mut neg_parts);
        return alloc::format!("^-(?:{})$", neg_parts.join("|"));
    }
    let mut parts = alloc::vec![String::from("-[1-9][0-9]*")];
    push_unsigned_range_regex(0, hi.unsigned_abs(), &mut parts);
    alloc::format!("^(?:{})$", parts.join("|"))
}

#[derive(Clone)]
enum ActiveModelState {
    Entered,
    ResolvingRef,
    Placeholder,
    Resolved(JsonSchemaVal),
}

struct ActiveModelEntry {
    gen_id: usize,
    schema_id: Cow<'static, str>,
    state: ActiveModelState,
}

std::thread_local! {
    static ACTIVE_MODELS: RefCell<Vec<ActiveModelEntry>> = const { RefCell::new(Vec::new()) };
    static PROBING_FALSE_KEYS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn generator_id(generator: &SchemarsGenerator) -> usize {
    core::ptr::from_ref(generator).addr()
}

struct ActiveModelGuard;

impl Drop for ActiveModelGuard {
    fn drop(&mut self) {
        ACTIVE_MODELS.with(|stack| {
            drop(stack.borrow_mut().pop());
        });
    }
}

struct FalseKeyProbeGuard;

impl Drop for FalseKeyProbeGuard {
    fn drop(&mut self) {
        PROBING_FALSE_KEYS.with(|stack| {
            drop(stack.borrow_mut().pop());
        });
    }
}

fn is_active_model_id(gen_id: usize, schema_id: &str) -> bool {
    ACTIVE_MODELS.with(|stack| {
        stack.borrow().iter().any(|e| e.gen_id == gen_id && e.schema_id.as_ref() == schema_id)
    })
}

fn is_probing_false_key(schema_id: &str) -> bool {
    PROBING_FALSE_KEYS.with(|stack| stack.borrow().iter().any(|s| s == schema_id))
}

fn defs_ref_prefix(generator: &SchemarsGenerator) -> String {
    let path = generator.settings().definitions_path.as_ref();
    let path = path.strip_prefix('#').unwrap_or(path);
    let path = path.strip_suffix('/').unwrap_or(path);
    alloc::format!("#{path}/")
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_utf8(encoded: &str) -> Option<String> {
    let bytes = encoded.as_bytes();
    let mut raw = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let pct_byte = if bytes[i] == b'%' && i + 2 < bytes.len() {
            match (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                (Some(hi), Some(lo)) => Some((hi << 4) | lo),
                _ => None,
            }
        } else {
            None
        };
        if let Some(decoded_byte) = pct_byte {
            raw.push(decoded_byte);
            i += 3;
        } else {
            raw.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(raw).ok()
}

fn unescape_pointer_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    let mut chars = segment.chars();
    while let Some(c) = chars.next() {
        if c == '~' {
            match chars.next() {
                Some('0') | None => out.push('~'),
                Some('1') => out.push('/'),
                Some(other) => {
                    out.push('~');
                    out.push(other);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_pointer_segments(ref_str: &str) -> Option<Vec<String>> {
    let frag = ref_str.strip_prefix('#')?;
    let decoded = percent_decode_utf8(frag)?;
    let rest = decoded.strip_prefix('/')?;
    Some(rest.split('/').map(unescape_pointer_segment).collect())
}

fn split_defs_tail(ref_str: &str, ref_prefix: &str) -> Option<Vec<String>> {
    let prefix = ref_prefix.strip_suffix('/').unwrap_or(ref_prefix);
    let prefix_segs = parse_pointer_segments(prefix)?;
    let segs = parse_pointer_segments(ref_str)?;
    if segs.len() <= prefix_segs.len() || segs[..prefix_segs.len()] != prefix_segs[..] {
        return None;
    }
    Some(segs[prefix_segs.len()..].to_vec())
}

fn resolved_def_name(ref_str: &str, ref_prefix: &str) -> Option<String> {
    let tail = split_defs_tail(ref_str, ref_prefix)?;
    if tail.len() == 1 { Some(tail[0].clone()) } else { None }
}

fn resolve_ref_in_defs<'a>(
    ref_str: &str,
    defs: &'a Map<String, Value>,
    ref_prefix: &str,
) -> Option<&'a Value> {
    let tail = split_defs_tail(ref_str, ref_prefix)?;
    let mut cur = defs.get(&tail[0])?;
    for seg in &tail[1..] {
        cur = match cur {
            Value::Object(map) => map.get(seg)?,
            Value::Array(arr) => arr.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

type DefsScope<'a> = (&'a Map<String, Value>, &'a str);
type VisitedRef = (usize, String);

fn scope_defs_for_obj<'a>(
    obj: &'a Map<String, Value>,
    outer: Option<DefsScope<'a>>,
) -> Option<DefsScope<'a>> {
    if !obj.contains_key("$id") {
        return outer;
    }
    if let Some(local) = obj.get("$defs").and_then(Value::as_object) {
        return Some((local, "#/$defs/"));
    }
    obj.get("definitions").and_then(Value::as_object).map(|local| (local, "#/definitions/"))
}

fn value_has_false_ref(
    val: &Value,
    scope: Option<DefsScope<'_>>,
    visited: &mut Vec<VisitedRef>,
) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    let local_scope = scope_defs_for_obj(obj, scope);
    if let Some(ref_str) = obj.get("$ref").and_then(Value::as_str) {
        if ref_str == "#" {
            return true;
        }
        if let Some((next_defs, next_prefix)) = local_scope
            && split_defs_tail(ref_str, next_prefix).is_some()
        {
            let key = (core::ptr::from_ref(next_defs).addr(), String::from(ref_str));
            if visited.contains(&key) {
                return true;
            }
            let Some(target) = resolve_ref_in_defs(ref_str, next_defs, next_prefix) else {
                return true;
            };
            if target.as_bool() == Some(false) {
                return true;
            }
            visited.push(key);
            let found = value_has_false_ref(target, Some((next_defs, next_prefix)), visited);
            drop(visited.pop());
            if found {
                return true;
            }
        }
    }
    for combinator in ["anyOf", "oneOf", "allOf"] {
        if let Some(branches) = obj.get(combinator).and_then(Value::as_array)
            && branches.iter().any(|b| value_has_false_ref(b, local_scope, visited))
        {
            return true;
        }
    }
    false
}

fn is_non_string_keyable_value(
    val: &Value,
    scope: Option<DefsScope<'_>>,
    allow_bool_false: bool,
    allow_ref_bool_false: bool,
    visited: &mut Vec<VisitedRef>,
) -> bool {
    if allow_bool_false && val.as_bool() == Some(false) {
        return true;
    }
    let Some(obj) = val.as_object() else {
        return false;
    };
    if let Some(ty) = obj.get("type").and_then(Value::as_str)
        && matches!(ty, "object" | "array" | "null")
    {
        return true;
    }
    let local_scope = scope_defs_for_obj(obj, scope);
    if let Some(ref_str) = obj.get("$ref").and_then(Value::as_str)
        && let Some((next_defs, next_prefix)) = local_scope
    {
        let key = (core::ptr::from_ref(next_defs).addr(), String::from(ref_str));
        if !visited.contains(&key)
            && let Some(target) = resolve_ref_in_defs(ref_str, next_defs, next_prefix)
        {
            visited.push(key);
            let non_keyable = is_non_string_keyable_value(
                target,
                Some((next_defs, next_prefix)),
                allow_ref_bool_false,
                allow_ref_bool_false,
                visited,
            );
            drop(visited.pop());
            if non_keyable {
                return true;
            }
        }
    }
    if let Some(branches) = obj.get("allOf").and_then(Value::as_array)
        && branches.iter().any(|b| {
            is_non_string_keyable_value(b, local_scope, true, allow_ref_bool_false, visited)
        })
    {
        return true;
    }
    for combinator in ["anyOf", "oneOf"] {
        if let Some(branches) = obj.get(combinator).and_then(Value::as_array)
            && !branches.is_empty()
            && branches.iter().all(|b| {
                is_non_string_keyable_value(b, local_scope, true, allow_ref_bool_false, visited)
            })
        {
            return true;
        }
    }
    false
}

#[derive(Default)]
struct IntKeySpec {
    uninhabited: bool,
    min: Option<i128>,
    max: Option<i128>,
    allowed: Option<Vec<i128>>,
    excluded: Vec<i128>,
}

fn is_annotation_key(k: &str) -> bool {
    matches!(
        k,
        "$schema"
            | "$comment"
            | "title"
            | "description"
            | "default"
            | "examples"
            | "readOnly"
            | "writeOnly"
            | "deprecated"
            | "$defs"
            | "definitions"
            | "$id"
            | "$anchor"
            | "$dynamicAnchor"
    )
}

fn is_plain_layer_only_meta(obj: &Map<String, Value>) -> bool {
    obj.keys().all(|k| matches!(k.as_str(), "$ref" | "type") || is_annotation_key(k))
}

fn apply_int_lower_decimal(
    spec: &mut IntKeySpec,
    dec: &JsonDecimal,
    exclusive: bool,
) -> Option<()> {
    let bound = match *dec {
        JsonDecimal::Int(n) => {
            if exclusive {
                n.checked_add(1)?
            } else {
                n
            }
        }
        JsonDecimal::Between { ceil, .. } => ceil,
        JsonDecimal::NotNumber | JsonDecimal::OutOfRange => return None,
    };
    spec.min = Some(spec.min.map_or(bound, |prev| prev.max(bound)));
    Some(())
}

fn apply_int_upper_decimal(
    spec: &mut IntKeySpec,
    dec: &JsonDecimal,
    exclusive: bool,
) -> Option<()> {
    let bound = match *dec {
        JsonDecimal::Int(n) => {
            if exclusive {
                n.checked_sub(1)?
            } else {
                n
            }
        }
        JsonDecimal::Between { floor, .. } => floor,
        JsonDecimal::NotNumber | JsonDecimal::OutOfRange => return None,
    };
    spec.max = Some(spec.max.map_or(bound, |prev| prev.min(bound)));
    Some(())
}

fn intersect_allowed(spec: &mut IntKeySpec, incoming: Vec<i128>) {
    match &mut spec.allowed {
        Some(existing) => existing.retain(|n| incoming.contains(n)),
        None => spec.allowed = Some(incoming),
    }
}

fn apply_int_not(spec: &mut IntKeySpec, val: &Value) -> Option<()> {
    if let Some(b) = val.as_bool() {
        if b {
            spec.uninhabited = true;
        }
        return Some(());
    }
    let not_obj = val.as_object()?;
    if not_obj.is_empty() {
        spec.uninhabited = true;
        return Some(());
    }
    if not_obj.len() != 1 {
        return None;
    }
    if let Some(c) = not_obj.get("const") {
        return match parse_json_decimal(c) {
            JsonDecimal::Int(n) => {
                if !spec.excluded.contains(&n) {
                    spec.excluded.push(n);
                }
                Some(())
            }
            JsonDecimal::NotNumber | JsonDecimal::Between { .. } => Some(()),
            JsonDecimal::OutOfRange => None,
        };
    }
    if let Some(arr) = not_obj.get("enum").and_then(Value::as_array) {
        for item in arr {
            match parse_json_decimal(item) {
                JsonDecimal::Int(n) => {
                    if !spec.excluded.contains(&n) {
                        spec.excluded.push(n);
                    }
                }
                JsonDecimal::NotNumber | JsonDecimal::Between { .. } => {}
                JsonDecimal::OutOfRange => return None,
            }
        }
        return Some(());
    }
    None
}

fn apply_int_layer(spec: &mut IntKeySpec, obj: &Map<String, Value>) -> Option<()> {
    for (k, v) in obj {
        match k.as_str() {
            "$ref" | "type" | "format" | "minLength" | "maxLength" => {}
            key if is_annotation_key(key) => {}
            "minimum" => apply_int_lower_decimal(spec, &parse_json_decimal(v), false)?,
            "exclusiveMinimum" => apply_int_lower_decimal(spec, &parse_json_decimal(v), true)?,
            "maximum" => apply_int_upper_decimal(spec, &parse_json_decimal(v), false)?,
            "exclusiveMaximum" => apply_int_upper_decimal(spec, &parse_json_decimal(v), true)?,
            "const" => match parse_json_decimal(v) {
                JsonDecimal::Int(n) => intersect_allowed(spec, alloc::vec![n]),
                JsonDecimal::NotNumber | JsonDecimal::Between { .. } => spec.uninhabited = true,
                JsonDecimal::OutOfRange => return None,
            },
            "enum" => {
                let arr = v.as_array()?;
                let mut ints = Vec::new();
                for item in arr {
                    match parse_json_decimal(item) {
                        JsonDecimal::Int(n) => {
                            if !ints.contains(&n) {
                                ints.push(n);
                            }
                        }
                        JsonDecimal::NotNumber | JsonDecimal::Between { .. } => {}
                        JsonDecimal::OutOfRange => return None,
                    }
                }
                intersect_allowed(spec, ints);
            }
            "not" => apply_int_not(spec, v)?,
            _ => return None,
        }
    }
    Some(())
}

fn int_spec_to_property_names(spec: &IntKeySpec) -> Value {
    if spec.uninhabited {
        return Value::Bool(false);
    }
    if let (Some(lo), Some(hi)) = (spec.min, spec.max)
        && lo > hi
    {
        return Value::Bool(false);
    }
    if let Some(allowed) = &spec.allowed {
        let vals: Vec<Value> = allowed
            .iter()
            .copied()
            .filter(|n| {
                spec.min.is_none_or(|lo| *n >= lo)
                    && spec.max.is_none_or(|hi| *n <= hi)
                    && !spec.excluded.contains(n)
            })
            .map(|n| Value::String(n.to_string()))
            .collect();
        if vals.is_empty() {
            return Value::Bool(false);
        }
        let mut pn = Map::new();
        pn.insert(String::from("type"), Value::from("string"));
        pn.insert(String::from("enum"), Value::Array(vals));
        return Value::Object(pn);
    }
    let mut pn = Map::new();
    pn.insert(String::from("type"), Value::from("string"));
    if spec.excluded.len() == 1 {
        let mut not_obj = Map::new();
        not_obj.insert(String::from("const"), Value::String(spec.excluded[0].to_string()));
        pn.insert(String::from("not"), Value::Object(not_obj));
    } else if spec.excluded.len() > 1 {
        let mut not_obj = Map::new();
        not_obj.insert(
            String::from("enum"),
            Value::Array(spec.excluded.iter().map(|n| Value::String(n.to_string())).collect()),
        );
        pn.insert(String::from("not"), Value::Object(not_obj));
    }
    match (spec.min, spec.max) {
        (Some(lo), Some(hi)) if hi.abs_diff(lo) <= 64 => {
            let mut vals = Vec::new();
            for step in 0..=hi.abs_diff(lo) {
                vals.push(Value::String(lo.wrapping_add_unsigned(step).to_string()));
            }
            pn.insert(String::from("enum"), Value::Array(vals));
        }
        (Some(lo), Some(hi)) => {
            pn.insert(String::from("pattern"), Value::String(int_range_regex(lo, hi)));
        }
        (Some(lo), None) => {
            pn.insert(String::from("pattern"), Value::String(int_ge_regex(lo)));
        }
        (None, Some(hi)) => {
            pn.insert(String::from("pattern"), Value::String(int_le_regex(hi)));
        }
        (None, None) => {
            pn.insert(String::from("pattern"), Value::from("^(0|-?[1-9][0-9]*)$"));
        }
    }
    Value::Object(pn)
}

enum ResolvedKey {
    Uninhabited,
    String(Map<String, Value>),
    Boolean,
    Integer(IntKeySpec),
    Untyped(Map<String, Value>),
}

fn merge_u64_bound(base: &mut Map<String, Value>, key: &str, incoming: u64, take_max: bool) {
    let merged = match base.get(key).and_then(json_u64_len) {
        Some(existing) if take_max => existing.max(incoming),
        Some(existing) => existing.min(incoming),
        None => incoming,
    };
    base.insert(String::from(key), Value::from(merged));
}

const JSON_TY_NULL: u8 = 1 << 0;
const JSON_TY_BOOL: u8 = 1 << 1;
const JSON_TY_OBJECT: u8 = 1 << 2;
const JSON_TY_ARRAY: u8 = 1 << 3;
const JSON_TY_INT: u8 = 1 << 4;
const JSON_TY_FLOAT: u8 = 1 << 5;
const JSON_TY_NUMBER: u8 = JSON_TY_INT | JSON_TY_FLOAT;
const JSON_TY_STRING: u8 = 1 << 6;

fn json_type_name_mask(name: &str) -> u8 {
    match name {
        "null" => JSON_TY_NULL,
        "boolean" => JSON_TY_BOOL,
        "object" => JSON_TY_OBJECT,
        "array" => JSON_TY_ARRAY,
        "integer" => JSON_TY_INT,
        "number" => JSON_TY_NUMBER,
        "string" => JSON_TY_STRING,
        _ => 0,
    }
}

fn json_type_mask(val: &Value) -> Option<u8> {
    match val {
        Value::String(s) => {
            let mask = json_type_name_mask(s);
            (mask != 0).then_some(mask)
        }
        Value::Array(arr) => {
            let mut mask = 0_u8;
            for item in arr {
                let bits = json_type_name_mask(item.as_str()?);
                if bits == 0 {
                    return None;
                }
                mask |= bits;
            }
            (mask != 0).then_some(mask)
        }
        _ => None,
    }
}

fn mask_to_json_type(mask: u8) -> Option<Value> {
    let mut names: Vec<&'static str> = Vec::new();
    for (name, bit) in [
        ("null", JSON_TY_NULL),
        ("boolean", JSON_TY_BOOL),
        ("object", JSON_TY_OBJECT),
        ("array", JSON_TY_ARRAY),
        ("string", JSON_TY_STRING),
    ] {
        if mask & bit != 0 {
            names.push(name);
        }
    }
    if mask & JSON_TY_NUMBER == JSON_TY_NUMBER {
        names.push("number");
    } else if mask & JSON_TY_INT != 0 {
        names.push("integer");
    }
    match names.len() {
        0 => None,
        1 => Some(Value::from(names[0])),
        _ => Some(Value::Array(names.into_iter().map(Value::from).collect())),
    }
}

fn value_contains_ref(val: &Value) -> bool {
    value_contains_key(val, &["$ref", "$dynamicRef", "$recursiveRef"])
}

// A copied identifier or anchor could clash with another one in the document.
fn is_self_contained(val: &Value) -> bool {
    !value_contains_ref(val) && !value_contains_key(val, &["$id", "$anchor", "$dynamicAnchor"])
}

fn value_contains_key(val: &Value, keys: &[&str]) -> bool {
    match val {
        Value::Object(map) => {
            keys.iter().any(|key| map.contains_key(*key))
                || map.values().any(|v| value_contains_key(v, keys))
        }
        Value::Array(arr) => arr.iter().any(|v| value_contains_key(v, keys)),
        _ => false,
    }
}

fn has_uri_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let mut bytes = scheme.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

fn normalize_uri_path(path: &str) -> String {
    let mut segs: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                let _ = segs.pop();
            }
            other => segs.push(other),
        }
    }
    let mut out = String::from("/");
    out.push_str(&segs.join("/"));
    if path.ends_with('/') && out.len() > 1 {
        out.push('/');
    }
    out
}

fn resolve_ref_base(old_id: &str, target_base: &str) -> Option<String> {
    if target_base == old_id {
        return Some(String::from(old_id));
    }
    if has_uri_scheme(target_base) {
        return None;
    }
    let (scheme, after_scheme) = old_id.split_once("://")?;
    let (authority, old_rest) = match after_scheme.find(['/', '?']) {
        Some(pos) => (&after_scheme[..pos], &after_scheme[pos..]),
        None => (after_scheme, ""),
    };
    if target_base.starts_with("//") {
        return Some(alloc::format!("{scheme}:{target_base}"));
    }
    let old_path = old_rest.split_once('?').map_or(old_rest, |(p, _)| p);
    if target_base.starts_with('?') {
        return Some(alloc::format!("{scheme}://{authority}{old_path}{target_base}"));
    }
    let (rel_path, rel_query) = match target_base.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target_base, None),
    };
    let merged_path = if rel_path.starts_with('/') {
        normalize_uri_path(rel_path)
    } else {
        let base_dir = match old_path.rfind('/') {
            Some(slash) => &old_path[..=slash],
            None => "/",
        };
        normalize_uri_path(&alloc::format!("{base_dir}{rel_path}"))
    };
    let mut resolved = alloc::format!("{scheme}://{authority}{merged_path}");
    if let Some(q) = rel_query {
        resolved.push('?');
        resolved.push_str(q);
    }
    Some(resolved)
}

fn rebase_definition_ref(target: &str, old_id: &str, new_id: &str) -> Option<String> {
    let (target_base, _) = target.split_once('#')?;
    if target_base.is_empty() {
        return None;
    }
    let frag = &target[target_base.len()..];
    let segs = parse_pointer_segments(frag)?;
    if segs.len() < 2 || !matches!(segs[0].as_str(), "$defs" | "definitions") {
        return None;
    }
    let resolved = resolve_ref_base(old_id, target_base)?;
    (resolved == old_id).then(|| alloc::format!("{new_id}{frag}"))
}

// Rewrite `$ref` targets resolving into the copied `$defs`/`definitions`
// resource to match the scoped `$id`. Recurse only into keywords that hold
// subschemas, so data (`const`, `examples`) and unknown annotations keep
// `$ref`-like objects.
fn move_definition_refs(schema: &mut Map<String, Value>, old_id: &str, new_id: &str) {
    for (key, v) in schema.iter_mut() {
        match (key.as_str(), v) {
            ("$ref", Value::String(target)) => {
                if let Some(moved) = rebase_definition_ref(target, old_id, new_id) {
                    *target = moved;
                }
            }
            // Keys of these maps are user names, so every object value is a subschema.
            // Array values of `dependencies` list property names.
            (
                "$defs" | "definitions" | "properties" | "patternProperties" | "dependentSchemas"
                | "dependencies",
                Value::Object(named),
            ) => {
                for sub in named.values_mut().filter_map(Value::as_object_mut) {
                    move_definition_refs(sub, old_id, new_id);
                }
            }
            (
                "items"
                | "additionalItems"
                | "unevaluatedItems"
                | "contains"
                | "additionalProperties"
                | "unevaluatedProperties"
                | "propertyNames"
                | "not"
                | "if"
                | "then"
                | "else"
                | "contentSchema",
                Value::Object(sub),
            ) => move_definition_refs(sub, old_id, new_id),
            ("items" | "prefixItems" | "allOf" | "anyOf" | "oneOf", Value::Array(items)) => {
                for sub in items.iter_mut().filter_map(Value::as_object_mut) {
                    move_definition_refs(sub, old_id, new_id);
                }
            }
            _ => {}
        }
    }
}

fn attach_resource_scope(
    dst: &mut Map<String, Value>,
    src: &Map<String, Value>,
    id_str: &str,
    res_idx: usize,
) {
    let base = id_str.split_once('#').map_or(id_str, |(b, _)| b);
    let sep = if base.contains('?') { '&' } else { '?' };
    let new_id = alloc::format!("{base}{sep}verin_res={res_idx}");
    for key in ["$defs", "definitions"] {
        if let Some(v) = src.get(key) {
            dst.insert(String::from(key), v.clone());
        }
    }
    // Only rewrite absolute URIs; relative `$id` values can resolve differently in nested scopes.
    if has_uri_scheme(base) {
        move_definition_refs(dst, base, &new_id);
    }
    dst.insert(String::from("$id"), Value::String(new_id));
}

fn push_all_of_object(base: &mut Map<String, Value>, entry: Map<String, Value>) {
    if let Some(Value::Array(arr)) = base.get_mut("allOf") {
        arr.push(Value::Object(entry));
    } else {
        base.insert(String::from("allOf"), Value::Array(alloc::vec![Value::Object(entry)]));
    }
}

fn merge_type_field(base: &mut Map<String, Value>, layer: &Map<String, Value>) -> bool {
    if let Some(layer_ty) = layer.get("type") {
        if let Some(base_ty) = base.get("type") {
            if let (Some(base_mask), Some(layer_mask)) =
                (json_type_mask(base_ty), json_type_mask(layer_ty))
            {
                let Some(intersected) = mask_to_json_type(base_mask & layer_mask) else {
                    return false;
                };
                base.insert(String::from("type"), intersected);
            }
        } else {
            base.insert(String::from("type"), layer_ty.clone());
        }
    }
    true
}

// JSON object keys are never null, so strip `null` from `Option<K>` key types.
fn drop_null_type(schema: &mut Map<String, Value>) {
    let mask = schema.get("type").and_then(json_type_mask).unwrap_or(0);
    if let Some(ty) = mask_to_json_type(mask & !JSON_TY_NULL) {
        schema.insert(String::from("type"), ty);
    }
}

type ResourceOwner<'a> = (&'a Map<String, Value>, &'a str);

fn merge_string_sibling_layer(
    base: &mut Map<String, Value>,
    layer: &Map<String, Value>,
    layer_res: Option<ResourceOwner<'_>>,
    res_counter: &mut usize,
) {
    if let Some(n) = layer.get("minLength").and_then(json_u64_len) {
        merge_u64_bound(base, "minLength", n, true);
    }
    if let Some(n) = layer.get("maxLength").and_then(json_u64_len) {
        merge_u64_bound(base, "maxLength", n, false);
    }
    let mut isolated = Map::new();
    for (k, v) in layer {
        if matches!(
            k.as_str(),
            "$ref"
                | "$id"
                | "$defs"
                | "definitions"
                | "$schema"
                | "title"
                | "description"
                | "type"
                | "minLength"
                | "maxLength"
                | "minimum"
                | "maximum"
        ) {
            continue;
        }
        let must_isolate = matches!(k.as_str(), "if" | "then" | "else")
            || base.contains_key(k)
            || (layer_res.is_some() && value_contains_ref(v));
        if must_isolate {
            isolated.insert(k.clone(), v.clone());
        } else {
            base.insert(k.clone(), v.clone());
        }
    }
    if !isolated.is_empty() {
        if let Some((res_obj, res_id)) = layer_res
            && isolated.values().any(value_contains_ref)
        {
            attach_resource_scope(&mut isolated, res_obj, res_id, *res_counter);
            *res_counter += 1;
        }
        push_all_of_object(base, isolated);
    }
}

fn resolve_key_object(
    key_schema: &JsonSchemaVal,
    defs: &Map<String, Value>,
    ref_prefix: &str,
) -> Option<ResolvedKey> {
    let mut cur = key_schema.as_value();
    let mut cur_scope: Option<DefsScope<'_>> = Some((defs, ref_prefix));
    let mut cur_resource: Option<ResourceOwner<'_>> = None;
    let mut visited: Vec<VisitedRef> = Vec::new();
    let mut layers: Vec<(&Map<String, Value>, Option<ResourceOwner<'_>>)> = Vec::new();
    // Boolean `true` is semantically equivalent to `{}` (unconstrained schema).
    let anything = Map::new();
    loop {
        let obj = if cur.as_bool() == Some(true) { &anything } else { cur.as_object()? };
        if let Some(id_str) = obj.get("$id").and_then(Value::as_str) {
            cur_resource = Some((obj, id_str));
        }
        let Some(ref_str) = obj.get("$ref").and_then(Value::as_str) else {
            let mut merged = obj.clone();
            for &(layer, _) in layers.iter().rev() {
                if !merge_type_field(&mut merged, layer) {
                    return Some(ResolvedKey::Uninhabited);
                }
            }
            drop_null_type(&mut merged);
            match merged.get("type").and_then(Value::as_str) {
                Some("string") => {
                    let mut res_counter = 0_usize;
                    if let Some((res_obj, res_id)) = cur_resource {
                        merged.remove("$id");
                        merged.remove("$defs");
                        merged.remove("definitions");
                        let mut target_iso = Map::new();
                        merged.retain(|k, v| {
                            if matches!(k.as_str(), "if" | "then" | "else") || value_contains_ref(v)
                            {
                                target_iso.insert(k.clone(), core::mem::replace(v, Value::Null));
                                false
                            } else {
                                true
                            }
                        });
                        if !target_iso.is_empty() {
                            attach_resource_scope(&mut target_iso, res_obj, res_id, res_counter);
                            res_counter += 1;
                            push_all_of_object(&mut merged, target_iso);
                        }
                    }
                    for (layer, layer_res) in layers.into_iter().rev() {
                        merge_string_sibling_layer(&mut merged, layer, layer_res, &mut res_counter);
                    }
                    let str_empty = match (
                        merged.get("minLength").and_then(json_u64_len),
                        merged.get("maxLength").and_then(json_u64_len),
                    ) {
                        (Some(lo), Some(hi)) => lo > hi,
                        _ => false,
                    };
                    if str_empty {
                        return Some(ResolvedKey::Uninhabited);
                    }
                    return Some(ResolvedKey::String(merged));
                }
                Some("boolean") => {
                    let exact = is_plain_layer_only_meta(&merged)
                        && layers.iter().all(|&(layer, _)| is_plain_layer_only_meta(layer));
                    return exact.then_some(ResolvedKey::Boolean);
                }
                Some("integer") => {
                    let mut spec = IntKeySpec::default();
                    apply_int_layer(&mut spec, &merged)?;
                    for (layer, _) in layers.into_iter().rev() {
                        apply_int_layer(&mut spec, layer)?;
                    }
                    return Some(ResolvedKey::Integer(spec));
                }
                Some(_) => return None,
                None => {
                    if !layers.iter().all(|&(layer, _)| is_plain_layer_only_meta(layer)) {
                        return None;
                    }
                    return Some(ResolvedKey::Untyped(merged));
                }
            }
        };
        let (next_defs, next_prefix) = scope_defs_for_obj(obj, cur_scope)?;
        let visit_key = (core::ptr::from_ref(next_defs).addr(), String::from(ref_str));
        if visited.contains(&visit_key) {
            return None;
        }
        visited.push(visit_key);
        layers.push((obj, cur_resource));
        cur = resolve_ref_in_defs(ref_str, next_defs, next_prefix)?;
        cur_scope = Some((next_defs, next_prefix));
    }
}

// Only copy self-contained string alternatives. Object branches may refer to
// the map under construction; other key types can introduce their own wire names.
fn filter_string_union_branches(branches: &[Value]) -> Option<Vec<Value>> {
    let mut strings = Vec::new();
    for branch in branches {
        match branch.get("type")?.as_str()? {
            "object" | "array" | "null" => {}
            "string" if is_self_contained(branch) => strings.push(branch.clone()),
            _ => return None,
        }
    }
    (!strings.is_empty()).then_some(strings)
}

fn string_union_names(obj: &Map<String, Value>) -> Option<Value> {
    let mut names = Map::new();
    let mut found_union = false;
    for combinator in ["oneOf", "anyOf"] {
        if let Some(raw) = obj.get(combinator) {
            let strings = filter_string_union_branches(raw.as_array()?)?;
            names.insert(String::from(combinator), Value::Array(strings));
            found_union = true;
        }
    }
    if !found_union {
        return None;
    }
    for (k, v) in obj {
        if matches!(
            k.as_str(),
            "oneOf"
                | "anyOf"
                | "$id"
                | "$defs"
                | "definitions"
                | "$schema"
                | "title"
                | "description"
        ) {
            continue;
        }
        if !is_self_contained(v) {
            return None;
        }
        names.insert(k.clone(), v.clone());
    }
    Some(Value::Object(names))
}

fn key_schema_to_property_names(
    key_schema: &JsonSchemaVal,
    defs: &Map<String, Value>,
    ref_prefix: &str,
    allow_ref_bool_false: bool,
) -> Option<Value> {
    let mut visited = Vec::new();
    if is_non_string_keyable_value(
        key_schema.as_value(),
        Some((defs, ref_prefix)),
        true,
        allow_ref_bool_false,
        &mut visited,
    ) {
        return Some(Value::Bool(false));
    }
    match resolve_key_object(key_schema, defs, ref_prefix)? {
        ResolvedKey::Uninhabited => Some(Value::Bool(false)),
        ResolvedKey::String(obj) => Some(Value::Object(obj)),
        ResolvedKey::Boolean => {
            let mut pn = Map::new();
            pn.insert(String::from("type"), Value::from("string"));
            pn.insert(
                String::from("enum"),
                Value::Array(alloc::vec![Value::from("true"), Value::from("false")]),
            );
            Some(Value::Object(pn))
        }
        ResolvedKey::Integer(spec) => Some(int_spec_to_property_names(&spec)),
        ResolvedKey::Untyped(obj) => string_union_names(&obj),
    }
}

fn is_proved_injective_json_type_id(target: TypeId) -> bool {
    const INJECTIVE_IDS: &[fn() -> TypeId] = &[
        TypeId::of::<bool>,
        TypeId::of::<char>,
        TypeId::of::<i8>,
        TypeId::of::<i16>,
        TypeId::of::<i32>,
        TypeId::of::<i64>,
        TypeId::of::<i128>,
        TypeId::of::<isize>,
        TypeId::of::<u8>,
        TypeId::of::<u16>,
        TypeId::of::<u32>,
        TypeId::of::<u64>,
        TypeId::of::<u128>,
        TypeId::of::<usize>,
        TypeId::of::<String>,
        TypeId::of::<core::num::NonZeroI8>,
        TypeId::of::<core::num::NonZeroI16>,
        TypeId::of::<core::num::NonZeroI32>,
        TypeId::of::<core::num::NonZeroI64>,
        TypeId::of::<core::num::NonZeroI128>,
        TypeId::of::<core::num::NonZeroIsize>,
        TypeId::of::<core::num::NonZeroU8>,
        TypeId::of::<core::num::NonZeroU16>,
        TypeId::of::<core::num::NonZeroU32>,
        TypeId::of::<core::num::NonZeroU64>,
        TypeId::of::<core::num::NonZeroU128>,
        TypeId::of::<core::num::NonZeroUsize>,
        #[cfg(feature = "uuid")]
        TypeId::of::<uuid::Uuid>,
        #[cfg(feature = "chrono")]
        TypeId::of::<chrono::NaiveDate>,
    ];
    INJECTIVE_IDS.iter().any(|get_id| get_id() == target)
}

fn f32_wire_f64(value: f32) -> f64 {
    let fallback = f64::from(value);
    serde_json::to_string(&value).ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(fallback)
}

fn float_schemars_impl(schema: &Schema, is_f32: bool) -> JsonSchemaVal {
    if is_f32 && let Schema::FloatInterval { min, max } = schema {
        let (lo_f32, hi_f32) = crate::boundary::float::f32_inward_bounds(*min, *max);
        let lo = f64::from(lo_f32).min(f32_wire_f64(lo_f32));
        let hi = f64::from(hi_f32).max(f32_wire_f64(hi_f32));
        let mut obj = Map::new();
        obj.insert(String::from("type"), Value::from("number"));
        obj.insert(String::from("minimum"), Value::from(lo));
        obj.insert(String::from("maximum"), Value::from(hi));
        return JsonSchemaVal::from(obj);
    }
    schema_to_schemars(schema)
}

/// Translate a float domain's canonical [`Schema`] into a `schemars` JSON
/// Schema. Bounds include each `f32` endpoint and its shortest `serde_json`
/// decimal parsed as `f64`; a `serde_json::Value` relay without
/// `float_roundtrip` can round that decimal outside the bounds.
#[must_use]
pub fn float_domain_schemars<T: crate::boundary::float::FloatCarrier>(
    schema: &Schema,
) -> JsonSchemaVal {
    float_schemars_impl(schema, T::IS_F32)
}

/// Translate a canonical `verin` [`Schema`] into a `schemars` JSON Schema
/// object (draft 2020-12 / `OpenAPI` 3.1 compatible).
#[must_use]
pub fn schema_to_schemars(schema: &Schema) -> JsonSchemaVal {
    match schema {
        Schema::Empty => JsonSchemaVal::from(false),
        Schema::Opaque => JsonSchemaVal::from(true),
        Schema::IntInterval { min, max } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("integer"));
            obj.insert(String::from("minimum"), i128_to_json_bound(*min, false));
            obj.insert(String::from("maximum"), i128_to_json_bound(*max, true));
            JsonSchemaVal::from(obj)
        }
        Schema::NonZeroIntInterval { min, max } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("integer"));
            obj.insert(String::from("minimum"), i128_to_json_bound(*min, false));
            obj.insert(String::from("maximum"), i128_to_json_bound(*max, true));
            let mut not_zero = Map::new();
            not_zero.insert(String::from("const"), Value::from(0_i64));
            obj.insert(String::from("not"), Value::Object(not_zero));
            JsonSchemaVal::from(obj)
        }
        Schema::FloatInterval { min, max } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("number"));
            obj.insert(String::from("minimum"), Value::from(*min));
            obj.insert(String::from("maximum"), Value::from(*max));
            JsonSchemaVal::from(obj)
        }
        Schema::Float32Interval { min, max } => {
            let lo = f64::from(*min).min(f32_wire_f64(*min));
            let hi = f64::from(*max).max(f32_wire_f64(*max));
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("number"));
            obj.insert(String::from("minimum"), Value::from(lo));
            obj.insert(String::from("maximum"), Value::from(hi));
            JsonSchemaVal::from(obj)
        }
        Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, opaque: _ } => {
            let min_bpc: usize =
                if charset.ascii_mask == 0 && charset.allow_non_ascii { 2 } else { 1 };
            let max_bpc: usize = if charset.allow_non_ascii { 4 } else { 1 };
            let eff_min = (*min_chars).max((*min_bytes).div_ceil(max_bpc));
            let eff_max = if charset.is_empty() {
                Some(0)
            } else {
                crate::algebra::schema::min_opt(*max_chars, max_bytes.map(|b| b / min_bpc))
            };
            let eff_charset = if charset.allow_non_ascii
                && max_bytes.is_some_and(|mb| eff_min >= mb && mb > 0)
            {
                crate::algebra::CharSet { ascii_mask: charset.ascii_mask, allow_non_ascii: false }
            } else {
                *charset
            };
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("string"));
            obj.insert(String::from("minLength"), Value::from(eff_min));
            if let Some(max_len) = eff_max {
                obj.insert(String::from("maxLength"), Value::from(max_len));
            }
            if let Some(pattern) = eff_charset.to_regex_pattern() {
                obj.insert(String::from("pattern"), Value::from(pattern));
            }
            JsonSchemaVal::from(obj)
        }
        Schema::ClosedSet { variants, .. } => {
            let values: Vec<Value> =
                variants.iter().map(|&v| Value::String(String::from(v))).collect();
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("string"));
            obj.insert(String::from("enum"), Value::Array(values));
            JsonSchemaVal::from(obj)
        }
        Schema::Seq { min_items, max_items, unique_items: _ } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("array"));
            obj.insert(String::from("minItems"), Value::from(*min_items));
            if let Some(max_i) = max_items {
                obj.insert(String::from("maxItems"), Value::from(*max_i));
            }
            JsonSchemaVal::from(obj)
        }
        Schema::Map { min_entries, max_entries } => {
            let mut obj = Map::new();
            obj.insert(String::from("type"), Value::from("object"));
            obj.insert(String::from("minProperties"), Value::from(*min_entries));
            if let Some(max_e) = max_entries {
                obj.insert(String::from("maxProperties"), Value::from(*max_e));
            }
            JsonSchemaVal::from(obj)
        }
    }
}

fn apply_discrete_lens(mut obj: Map<String, Value>, allowed_lens: &[usize]) -> JsonSchemaVal {
    let base_min = obj.get("minLength").and_then(Value::as_u64);
    let base_max = obj.get("maxLength").and_then(Value::as_u64);
    let filtered: Vec<usize> = allowed_lens
        .iter()
        .copied()
        .filter(|&len| {
            let len_u64 = u64::try_from(len).unwrap_or(u64::MAX);
            base_min.is_none_or(|lo| len_u64 >= lo) && base_max.is_none_or(|hi| len_u64 <= hi)
        })
        .collect();
    if filtered.is_empty() {
        return JsonSchemaVal::from(false);
    }
    if filtered.len() == 1 {
        let len = filtered[0];
        obj.insert(String::from("minLength"), Value::from(len));
        obj.insert(String::from("maxLength"), Value::from(len));
    } else {
        obj.remove("minLength");
        obj.remove("maxLength");
        let branches: Vec<Value> = filtered
            .iter()
            .map(|&len| {
                let mut branch = Map::new();
                branch.insert(String::from("minLength"), Value::from(len));
                branch.insert(String::from("maxLength"), Value::from(len));
                Value::Object(branch)
            })
            .collect();
        obj.insert(String::from("anyOf"), Value::Array(branches));
    }
    JsonSchemaVal::from(obj)
}

/// Translate an ASCII string [`Schema`] restricted to discrete byte lengths
/// into a JSON Schema using exact `minLength`/`maxLength` (for one surviving
/// length) or `anyOf` exact-length branches (for multiple lengths).
#[must_use]
pub fn str_discrete_lens_schemars(schema: &Schema, allowed_lens: &[usize]) -> JsonSchemaVal {
    if allowed_lens.is_empty() {
        return JsonSchemaVal::from(false);
    }
    let base = schema_to_schemars(schema);
    let Value::Object(obj) = Value::from(base.clone()) else {
        return base;
    };
    apply_discrete_lens(obj, allowed_lens)
}

/// Trimming normalizer active on a string domain for contract-aware JSON Schema
/// emission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrSchemaTrim {
    /// `Trim` (`str::trim`, stripping Unicode `char::is_whitespace` scalars).
    Unicode,
    /// `TrimAscii` (`str::trim_ascii`, stripping `[ \t\n\x0C\r]`).
    Ascii,
}

/// ASCII case-folding normalizer active on a string domain for contract-aware
/// JSON Schema emission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrSchemaCase {
    /// `ToAsciiLowercase` (`str::to_ascii_lowercase`).
    Lower,
    /// `ToAsciiUppercase` (`str::to_ascii_uppercase`).
    Upper,
}

const ASCII_WS_MASK: u128 = (1 << 0x09) | (1 << 0x0a) | (1 << 0x0c) | (1 << 0x0d) | (1 << 0x20);
const UNICODE_WS_ASCII_MASK: u128 = ASCII_WS_MASK | (1 << 0x0b);
const ASCII_WS_CLASS: &str = r"[\x09\x0a\x0c\x0d ]";
const NON_ASCII_WS_INNER: &str = r"\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000";
const UNICODE_WS_CLASS: &str =
    r"[\x09-\x0d \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]";
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

fn push_ascii_regex_char(out: &mut String, byte: u8) {
    if byte < 0x20 || byte == 0x7f {
        out.push_str(r"\x");
        out.push(char::from(HEX_DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(HEX_DIGITS[usize::from(byte & 0x0f)]));
    } else {
        let ch = char::from(byte);
        if matches!(ch, '\\' | '-' | ']' | '^' | '[') {
            out.push('\\');
        }
        out.push(ch);
    }
}

fn push_ascii_ranges(out: &mut String, mask: u128) {
    let mut b = 0_u8;
    while b < 128 {
        if (mask & (1_u128 << b)) == 0 {
            b += 1;
            continue;
        }
        let start = b;
        while b + 1 < 128 && (mask & (1_u128 << (b + 1))) != 0 {
            b += 1;
        }
        push_ascii_regex_char(out, start);
        if b > start + 1 {
            out.push('-');
            push_ascii_regex_char(out, b);
        } else if b == start + 1 {
            push_ascii_regex_char(out, b);
        }
        b += 1;
    }
}

fn preimage_case_charset(
    charset: crate::algebra::CharSet,
    case: Option<StrSchemaCase>,
) -> crate::algebra::CharSet {
    let lower_mask = crate::algebra::CharSet::ASCII_LOWERCASE.ascii_mask;
    let upper_mask = crate::algebra::CharSet::ASCII_UPPERCASE.ascii_mask;
    let ascii_mask = match case {
        Some(StrSchemaCase::Lower) => {
            (charset.ascii_mask & !upper_mask) | ((charset.ascii_mask & lower_mask) >> 32)
        }
        Some(StrSchemaCase::Upper) => {
            (charset.ascii_mask & !lower_mask) | ((charset.ascii_mask & upper_mask) << 32)
        }
        None => charset.ascii_mask,
    };
    crate::algebra::CharSet { ascii_mask, allow_non_ascii: charset.allow_non_ascii }
}

fn wrap_trim_pattern(body: crate::algebra::CharSet, trim: StrSchemaTrim) -> Option<String> {
    if body.allow_non_ascii && body.ascii_mask == u128::MAX {
        return None;
    }
    let (x_class, ws_ascii_mask, ws_has_non_ascii) = match trim {
        StrSchemaTrim::Ascii => (ASCII_WS_CLASS, ASCII_WS_MASK, false),
        StrSchemaTrim::Unicode => (UNICODE_WS_CLASS, UNICODE_WS_ASCII_MASK, true),
    };
    let y_ascii = body.ascii_mask & !ws_ascii_mask;
    let z_ascii = body.ascii_mask & ws_ascii_mask;
    let y_non_ascii = body.allow_non_ascii;
    let z_non_ascii = body.allow_non_ascii && ws_has_non_ascii;

    if y_ascii == 0 && !y_non_ascii {
        return Some(alloc::format!("^{x_class}*$"));
    }

    let mut y_class = String::new();
    if y_non_ascii {
        y_class.push_str("[^");
        push_ascii_ranges(&mut y_class, !y_ascii);
        if ws_has_non_ascii {
            y_class.push_str(NON_ASCII_WS_INNER);
        }
        y_class.push(']');
    } else {
        y_class.push('[');
        push_ascii_ranges(&mut y_class, y_ascii);
        y_class.push(']');
    }

    if z_ascii == 0 && !z_non_ascii {
        return Some(alloc::format!("^{x_class}*(?:{y_class}+{x_class}*)?$"));
    }

    let mut z_class = String::from("[");
    push_ascii_ranges(&mut z_class, z_ascii);
    if z_non_ascii {
        z_class.push_str(NON_ASCII_WS_INNER);
    }
    z_class.push(']');
    Some(alloc::format!("^{x_class}*(?:{y_class}(?:{z_class}*{y_class})*{x_class}*)?$"))
}

const fn str_norm_raw_cap(
    byte_ranges: &[(usize, usize)],
    char_ranges: &[(usize, usize)],
    discrete_bytes: &[usize],
) -> Option<usize> {
    let mut min_b = 0_usize;
    let mut max_b: Option<usize> = None;
    let mut i = 0;
    while i < byte_ranges.len() {
        let (lo, hi) = byte_ranges[i];
        if lo > min_b {
            min_b = lo;
        }
        max_b = match max_b {
            Some(prev) if prev <= hi => Some(prev),
            _ => Some(hi),
        };
        i += 1;
    }
    let mut min_c = 0_usize;
    let mut max_c: Option<usize> = None;
    let mut j = 0;
    while j < char_ranges.len() {
        let (lo, hi) = char_ranges[j];
        if lo > min_c {
            min_c = lo;
        }
        max_c = match max_c {
            Some(prev) if prev <= hi => Some(prev),
            _ => Some(hi),
        };
        j += 1;
    }
    if !discrete_bytes.is_empty() {
        let mut hi_d = 0_usize;
        let mut k = 0;
        while k < discrete_bytes.len() {
            let len = discrete_bytes[k];
            let ok_b = len >= min_b
                && match max_b {
                    Some(hi) => len <= hi,
                    None => true,
                };
            let ok_c = len >= min_c
                && match max_c {
                    Some(hi) => len <= hi.saturating_mul(4),
                    None => true,
                };
            if ok_b && ok_c && len > hi_d {
                hi_d = len;
            }
            k += 1;
        }
        max_b = Some(hi_d);
    }
    match (max_b, max_c) {
        (None, None) => None,
        (Some(b), None) => Some(if min_b > b { 0 } else { b }),
        (None, Some(c)) => Some(if min_c > c { 0 } else { c }),
        (Some(b), Some(c)) => {
            Some(if min_b > b || min_c > c || min_b > c.saturating_mul(4) || min_c > b {
                0
            } else if b <= c.saturating_mul(4) {
                b
            } else {
                c
            })
        }
    }
}

/// Translate a normalizing string domain's canonical post-normalization
/// [`Schema`] into a contract-aware `schemars` JSON Schema.
///
/// Under [`schemars::generate::Contract::Serialize`], emits the canonical
/// post-normalization schema (identical to [`schema_to_schemars`] or
/// [`str_discrete_lens_schemars`] when `discrete_bytes` applies to an
/// ASCII-only domain). Under [`schemars::generate::Contract::Deserialize`],
/// emits a sound over-approximation admitting every raw wire string accepted
/// by the domain's normalizers and decoder.
///
/// # Preconditions
///
/// - `schema` must be the domain's canonical post-normalization
///   [`Schema::Str`] (or [`Schema::Empty`] / [`Schema::Opaque`]).
/// - `byte_ranges` and `char_ranges` must list the domain's declared
///   `bytes(min..=max)` and `chars(min..=max)` bounds so the pre-slack
///   wire decode limit matches `StrLenCap::into_str_cap` without requiring the
///   `serde` feature.
/// - `discrete_bytes`, when non-empty, must list the byte lengths surviving
///   the intersection of all `bytes(a | b)` clauses on the domain; exact
///   discrete `anyOf` emission under `Serialize` or untrimmed `Deserialize`
///   applies only when the effective character set is ASCII-only (where UTF-8
///   byte length equals Unicode scalar length).
#[must_use]
pub fn str_normalized_schemars(
    schema: &Schema,
    byte_ranges: &[(usize, usize)],
    char_ranges: &[(usize, usize)],
    discrete_bytes: &[usize],
    trim: Option<StrSchemaTrim>,
    case: Option<StrSchemaCase>,
    generator: &SchemarsGenerator,
) -> JsonSchemaVal {
    let Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, opaque: _ } = schema
    else {
        return schema_to_schemars(schema);
    };
    let min_bpc: usize = if charset.ascii_mask == 0 && charset.allow_non_ascii { 2 } else { 1 };
    let max_bpc: usize = if charset.allow_non_ascii { 4 } else { 1 };
    let mut eff_min = (*min_chars).max((*min_bytes).div_ceil(max_bpc));
    let canon_max = if charset.is_empty() {
        Some(0)
    } else {
        crate::algebra::schema::min_opt(*max_chars, max_bytes.map(|b| b / min_bpc))
    };
    let eff_charset =
        if charset.allow_non_ascii && max_bytes.is_some_and(|mb| eff_min >= mb && mb > 0) {
            crate::algebra::CharSet { ascii_mask: charset.ascii_mask, allow_non_ascii: false }
        } else {
            *charset
        };

    if generator.contract().is_serialize() {
        if !discrete_bytes.is_empty() && !eff_charset.allow_non_ascii {
            return str_discrete_lens_schemars(schema, discrete_bytes);
        }
        return schema_to_schemars(schema);
    }

    let pre_case_charset = preimage_case_charset(eff_charset, case);
    let Some(trim_kind) = trim else {
        let mut obj = Map::new();
        obj.insert(String::from("type"), Value::from("string"));
        obj.insert(String::from("minLength"), Value::from(eff_min));
        if let Some(max_len) = canon_max {
            obj.insert(String::from("maxLength"), Value::from(max_len));
        }
        if let Some(pattern) = pre_case_charset.to_regex_pattern() {
            obj.insert(String::from("pattern"), Value::from(pattern));
        }
        if !discrete_bytes.is_empty() && !eff_charset.allow_non_ascii {
            return apply_discrete_lens(obj, discrete_bytes);
        }
        return JsonSchemaVal::from(obj);
    };

    if !discrete_bytes.is_empty() {
        let mut canon_lo: Option<usize> = None;
        for &len in discrete_bytes {
            let in_canon = len >= *min_bytes
                && max_bytes.is_none_or(|hi| len <= hi)
                && len >= *min_chars
                && (len == 0 || !charset.is_empty())
                && max_chars.is_none_or(|hi| len <= hi.saturating_mul(max_bpc))
                && (charset.ascii_mask != 0 || len != 1);
            if in_canon {
                canon_lo = Some(canon_lo.map_or(len, |prev| prev.min(len)));
            }
        }
        let Some(min_discrete) = canon_lo else {
            return JsonSchemaVal::from(false);
        };
        eff_min = eff_min.max(min_discrete.div_ceil(max_bpc));
    }

    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("string"));
    obj.insert(String::from("minLength"), Value::from(eff_min));
    if let Some(cap) = str_norm_raw_cap(byte_ranges, char_ranges, discrete_bytes) {
        obj.insert(
            String::from("maxLength"),
            Value::from(cap.saturating_add(crate::boundary::STR_NORM_SLACK)),
        );
    }
    if let Some(pattern) = wrap_trim_pattern(pre_case_charset, trim_kind) {
        obj.insert(String::from("pattern"), Value::from(pattern));
    }
    JsonSchemaVal::from(obj)
}

/// Build a conservative JSON Schema for `core::time::Duration` domains
/// admitting both canonical `{"secs": u64, "nanos": u32}` objects and
/// `[secs, nanos]` 2-element sequences accepted by `serde`, while rejecting
/// primitives, `null`, empty objects, and unknown fields.
#[must_use]
pub fn duration_domain_schemars() -> JsonSchemaVal {
    let mut secs = Map::new();
    secs.insert(String::from("type"), Value::from("integer"));
    secs.insert(String::from("minimum"), Value::from(0_u64));
    secs.insert(String::from("maximum"), Value::from(u64::MAX));

    let mut nanos = Map::new();
    nanos.insert(String::from("type"), Value::from("integer"));
    nanos.insert(String::from("minimum"), Value::from(0_u64));
    nanos.insert(String::from("maximum"), Value::from(u32::MAX));

    let mut props = Map::new();
    props.insert(String::from("secs"), Value::Object(secs.clone()));
    props.insert(String::from("nanos"), Value::Object(nanos.clone()));

    let mut obj_branch = Map::new();
    obj_branch.insert(String::from("type"), Value::from("object"));
    obj_branch.insert(String::from("properties"), Value::Object(props));
    obj_branch.insert(
        String::from("required"),
        Value::Array(alloc::vec![Value::from("secs"), Value::from("nanos")]),
    );
    obj_branch.insert(String::from("additionalProperties"), Value::Bool(false));

    let mut seq_branch = Map::new();
    seq_branch.insert(String::from("type"), Value::from("array"));
    seq_branch.insert(
        String::from("prefixItems"),
        Value::Array(alloc::vec![Value::Object(secs), Value::Object(nanos)]),
    );
    seq_branch.insert(String::from("minItems"), Value::from(2_u64));
    seq_branch.insert(String::from("maxItems"), Value::from(2_u64));
    seq_branch.insert(String::from("items"), Value::Bool(false));

    let mut out = Map::new();
    out.insert(
        String::from("anyOf"),
        Value::Array(alloc::vec![Value::Object(obj_branch), Value::Object(seq_branch)]),
    );
    JsonSchemaVal::from(out)
}

/// Build a conservative JSON Schema for `rust_decimal::Decimal` domains
/// (`{"type": ["string", "number"]}`) with no numeric bounds, admitting JSON
/// strings and numbers while rejecting booleans, `null`, arrays, and objects.
///
/// Numeric bounds are omitted because `rust_decimal` accepts both string and
/// number wire representations depending on its `serde` features and JSON
/// numbers are IEEE-754 binary floats.
#[must_use]
pub fn decimal_domain_schemars() -> JsonSchemaVal {
    let mut obj = Map::new();
    obj.insert(
        String::from("type"),
        Value::Array(alloc::vec![Value::from("string"), Value::from("number")]),
    );
    JsonSchemaVal::from(obj)
}

/// Build an exact singleton JSON Schema (`"const": "<YYYY-MM-DD>"`) for a
/// `chrono::NaiveDate` field pinned to a single CE day.
#[must_use]
pub fn singleton_date_field_schemars(ce_days: i32) -> JsonSchemaVal {
    let z = i64::from(ce_days) + 305;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);
    let iso = if year < 0 {
        alloc::format!("-{:04}-{month:02}-{day:02}", year.unsigned_abs())
    } else if year > 9999 {
        alloc::format!("+{year:05}-{month:02}-{day:02}")
    } else {
        alloc::format!("{year:04}-{month:02}-{day:02}")
    };
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("string"));
    if (0..=9999).contains(&year) {
        obj.insert(String::from("format"), Value::from("date"));
    }
    obj.insert(String::from("const"), Value::String(iso));
    JsonSchemaVal::from(obj)
}

/// Build a strict closed-object JSON Schema (`additionalProperties: false`,
/// every declared field required) for a `#[verin::model]` struct.
#[must_use]
pub fn model_object_schemars(fields: &[(&str, JsonSchemaVal)]) -> JsonSchemaVal {
    let mut properties = Map::new();
    let mut required = Vec::with_capacity(fields.len());
    for &(name, ref schema) in fields {
        properties.insert(String::from(name), Value::from(schema.clone()));
        required.push(Value::String(String::from(name)));
    }
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("object"));
    obj.insert(String::from("properties"), Value::Object(properties));
    obj.insert(String::from("required"), Value::Array(required));
    obj.insert(String::from("additionalProperties"), Value::Bool(false));
    JsonSchemaVal::from(obj)
}

/// Build an ISO-8601 4-digit calendar date JSON Schema
/// (`{"type": "string", "format": "date", "pattern": "^[0-9]{4}-..."}`).
///
/// The explicit 4-digit unsigned year pattern keeps this branch strictly
/// disjoint from signed extended years (`+YYYYY-...` / `-YYYY-...`) even under
/// default JSON Schema validators where `"format"` is annotation-only.
#[must_use]
pub fn date_field_schemars() -> JsonSchemaVal {
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("string"));
    obj.insert(String::from("format"), Value::from("date"));
    obj.insert(
        String::from("pattern"),
        Value::from(r"^[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$"),
    );
    JsonSchemaVal::from(obj)
}

/// Build a JSON Schema for a `chrono::NaiveDate` field whose range can extend
/// outside four-digit years (`0000..=9999`), combining strict RFC 3339
/// `"format": "date"` for 4-digit years with a disjoint signed extended-year
/// pattern (`+YYYYY-MM-DD`, `-YYYY-MM-DD`, `-YYYYY-MM-DD`) so malformed strings
/// and invalid 4-digit calendar dates remain rejected under strict validation.
#[must_use]
pub fn extended_date_field_schemars() -> JsonSchemaVal {
    let mut extended = Map::new();
    extended.insert(String::from("type"), Value::from("string"));
    extended.insert(
        String::from("pattern"),
        Value::from(r"^([+-][0-9]{5,}|-[0-9]{4})-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$"),
    );
    let mut obj = Map::new();
    obj.insert(
        String::from("oneOf"),
        Value::Array(alloc::vec![Value::from(date_field_schemars()), Value::Object(extended)]),
    );
    JsonSchemaVal::from(obj)
}

/// Build an HTTP/HTTPS URL JSON Schema (`{"type": "string", "minLength": 1, "maxLength": 2048, "pattern": "^https?://"}`).
///
/// Omits RFC 3986 `"format": "uri"` because `url::Url` implements the WHATWG
/// URL Standard (admitting paths such as `/discount/100%` or `/array[0]`),
/// ensuring strict format-validating JSON Schema consumers never reject valid
/// serialized HTTP/HTTPS URLs.
#[must_use]
pub fn http_url_schemars() -> JsonSchemaVal {
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("string"));
    obj.insert(String::from("minLength"), Value::from(1_u64));
    obj.insert(String::from("maxLength"), Value::from(crate::HTTP_URL_MAX_LEN));
    obj.insert(String::from("pattern"), Value::from("^https?://"));
    JsonSchemaVal::from(obj)
}

/// Build an RFC 9562 versioned UUID JSON Schema (`"format": "uuid"`, exact
/// 36-byte canonical hyphenated length, and version + RFC 4122/9562 variant pattern).
///
/// Enforces [`crate::UuidVersionGate`] at compile time so unsupported versions
/// (`0`, `2`, `9..=255`) fail compilation instead of producing an invalid pattern.
#[cfg(feature = "uuid")]
#[must_use]
pub fn uuid_version_schemars<const V: u8>() -> JsonSchemaVal {
    crate::kernel::force_gate::<crate::boundary::uuid::UuidVersionGate<V>>();
    let uuid_len = crate::boundary::uuid::UUID_STR_LEN;
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("string"));
    obj.insert(String::from("format"), Value::from("uuid"));
    obj.insert(String::from("minLength"), Value::from(uuid_len));
    obj.insert(String::from("maxLength"), Value::from(uuid_len));
    obj.insert(
        String::from("pattern"),
        Value::from(alloc::format!(
            "^[0-9a-fA-F]{{8}}-[0-9a-fA-F]{{4}}-{V}[0-9a-fA-F]{{3}}-[89abAB][0-9a-fA-F]{{3}}-[0-9a-fA-F]{{12}}$"
        )),
    );
    JsonSchemaVal::from(obj)
}

fn model_schema_guarded_impl(
    schema_id: Cow<'static, str>,
    generator: &mut SchemarsGenerator,
    reentrant_ref: &mut dyn FnMut(&mut SchemarsGenerator) -> JsonSchemaVal,
    build: &mut dyn FnMut(&mut SchemarsGenerator) -> JsonSchemaVal,
) -> JsonSchemaVal {
    let gen_id = generator_id(generator);
    let existing = ACTIVE_MODELS.with(|stack| {
        let s = stack.borrow();
        s.iter()
            .rposition(|e| e.gen_id == gen_id && e.schema_id.as_ref() == schema_id.as_ref())
            .map(|idx| (idx, s[idx].state.clone()))
    });
    if let Some((idx, prev)) = existing {
        match prev {
            ActiveModelState::Resolved(target) => return target,
            ActiveModelState::ResolvingRef => {
                // The generator now has this model pending, even on direct inline
                // entry. Ask it for the reference while it knows the actual root.
                ACTIVE_MODELS.with(|stack| {
                    stack.borrow_mut()[idx].state = ActiveModelState::Placeholder;
                });
                return reentrant_ref(generator);
            }
            ActiveModelState::Placeholder => return JsonSchemaVal::from(true),
            ActiveModelState::Entered => {
                ACTIVE_MODELS.with(|stack| {
                    stack.borrow_mut()[idx].state = ActiveModelState::ResolvingRef;
                });
                let ref_schema = reentrant_ref(generator);
                ACTIVE_MODELS.with(|stack| {
                    stack.borrow_mut()[idx].state = ActiveModelState::Resolved(ref_schema.clone());
                });
                return ref_schema;
            }
        }
    }
    let ref_prefix = defs_ref_prefix(generator);
    let entry_idx = ACTIVE_MODELS.with(|stack| {
        let mut s = stack.borrow_mut();
        let idx = s.len();
        s.push(ActiveModelEntry { gen_id, schema_id, state: ActiveModelState::Entered });
        idx
    });
    let guard = ActiveModelGuard;
    let schema = build(generator);
    let final_state = ACTIVE_MODELS.with(|stack| stack.borrow()[entry_idx].state.clone());
    drop(guard);
    if let ActiveModelState::Resolved(target_ref) = final_state
        && let Some(def_name) = target_ref
            .as_value()
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|r| resolved_def_name(r, &ref_prefix))
    {
        generator.definitions_mut().insert(def_name, Value::from(schema.clone()));
    }
    schema
}

/// Guard a `#[verin::model]` `JsonSchema` expansion against re-entrant
/// recursion (for example through nested or unconstrained `BTreeMap<Self, V>`
/// fields where `schemars` inlines the map and calls the key's `json_schema`
/// directly).
#[must_use]
pub fn model_schema_guarded<T: schemars::JsonSchema>(
    generator: &mut SchemarsGenerator,
    mut build: impl FnMut(&mut SchemarsGenerator) -> JsonSchemaVal,
) -> JsonSchemaVal {
    model_schema_guarded_impl(
        T::schema_id(),
        generator,
        &mut |g| g.subschema_for::<T>(),
        &mut build,
    )
}

fn build_seq_schemars(
    min_items: usize,
    max_items: Option<usize>,
    unique_items: bool,
    items: JsonSchemaVal,
) -> JsonSchemaVal {
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("array"));
    obj.insert(String::from("minItems"), Value::from(min_items));
    if let Some(max_i) = max_items {
        obj.insert(String::from("maxItems"), Value::from(max_i));
    }
    if unique_items {
        obj.insert(String::from("uniqueItems"), Value::from(true));
    }
    obj.insert(String::from("items"), Value::from(items));
    JsonSchemaVal::from(obj)
}

fn domain_seq_schemars_impl(
    min_items: usize,
    max_items: Option<usize>,
    unique_items: bool,
    elem_type_id: TypeId,
    items: JsonSchemaVal,
) -> JsonSchemaVal {
    build_seq_schemars(
        min_items,
        max_items,
        unique_items && is_proved_injective_json_type_id(elem_type_id),
        items,
    )
}

/// Build a JSON Schema array object carrying optional `maxItems`, an explicit
/// `uniqueItems` flag supplied by a caller that has already proved element JSON
/// uniqueness, and an explicit `items` subschema.
#[must_use]
pub fn domain_seq_schemars_with_unique(
    min_items: usize,
    max_items: Option<usize>,
    unique_items: bool,
    items: JsonSchemaVal,
) -> JsonSchemaVal {
    build_seq_schemars(min_items, max_items, unique_items, items)
}

/// Build a JSON Schema array object carrying optional `maxItems`, optional
/// `uniqueItems` (emitted only when `T` is a proved JSON-injective built-in
/// carrier), and an explicit `items` subschema.
#[must_use]
pub fn domain_seq_schemars<T: 'static>(
    min_items: usize,
    max_items: Option<usize>,
    unique_items: bool,
    items: JsonSchemaVal,
) -> JsonSchemaVal {
    domain_seq_schemars_impl(min_items, max_items, unique_items, TypeId::of::<T>(), items)
}

/// Build a bounded JSON Schema array object carrying an explicit `items` subschema.
#[must_use]
pub fn model_seq_schemars(
    min_items: usize,
    max_items: usize,
    items: JsonSchemaVal,
) -> JsonSchemaVal {
    domain_seq_schemars::<()>(min_items, Some(max_items), false, items)
}

fn model_map_schemars_with_prefix(
    min_entries: usize,
    max_entries: usize,
    key_schema: &JsonSchemaVal,
    defs: &Map<String, Value>,
    ref_prefix: &str,
    allow_ref_bool_false: bool,
    val_schema: JsonSchemaVal,
) -> JsonSchemaVal {
    let names = key_schema_to_property_names(key_schema, defs, ref_prefix, allow_ref_bool_false);
    map_with_names(min_entries, max_entries, names, val_schema)
}

fn map_with_names(
    min_entries: usize,
    max_entries: usize,
    names: Option<Value>,
    val_schema: JsonSchemaVal,
) -> JsonSchemaVal {
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("object"));
    obj.insert(String::from("minProperties"), Value::from(min_entries));
    obj.insert(String::from("maxProperties"), Value::from(max_entries));
    obj.insert(String::from("additionalProperties"), Value::from(val_schema));
    if let Some(prop_names) = names {
        obj.insert(String::from("propertyNames"), prop_names);
    }
    JsonSchemaVal::from(obj)
}

fn model_map_schemars_for_impl(
    min_entries: usize,
    max_entries: usize,
    key_schema_id: &str,
    subschema_k: &mut dyn FnMut(&mut SchemarsGenerator) -> JsonSchemaVal,
    probe_k: &mut dyn FnMut(&mut SchemarsGenerator) -> JsonSchemaVal,
    subschema_v: &mut dyn FnMut(&mut SchemarsGenerator) -> JsonSchemaVal,
    generator: &mut SchemarsGenerator,
) -> JsonSchemaVal {
    let gen_id = generator_id(generator);
    let key_schema = if is_active_model_id(gen_id, key_schema_id) {
        JsonSchemaVal::from(false)
    } else {
        subschema_k(generator)
    };
    let val_schema = subschema_v(generator);
    let ref_prefix = defs_ref_prefix(generator);
    let mut probe_visited = Vec::new();
    if value_has_false_ref(
        key_schema.as_value(),
        Some((generator.definitions(), &ref_prefix)),
        &mut probe_visited,
    ) && !is_probing_false_key(key_schema_id)
    {
        PROBING_FALSE_KEYS.with(|stack| stack.borrow_mut().push(String::from(key_schema_id)));
        let _guard = FalseKeyProbeGuard;
        let mut probe_gen = SchemarsGenerator::new(generator.settings().clone());
        let probed = probe_k(&mut probe_gen);
        let names =
            key_schema_to_property_names(&probed, probe_gen.definitions(), &ref_prefix, true);
        if let Some(names) = names.filter(is_self_contained) {
            return map_with_names(min_entries, max_entries, Some(names), val_schema);
        }
    }
    model_map_schemars_with_prefix(
        min_entries,
        max_entries,
        &key_schema,
        generator.definitions(),
        &ref_prefix,
        false,
        val_schema,
    )
}

/// Build a bounded JSON Schema object for a map carrier (`BTreeMap<K, V>`)
/// directly from `generator`, avoiding temporary local bindings in macro output.
///
/// `propertyNames` follows an exact-or-drop contract: it is emitted only when
/// every validation constraint on the key schema translates faithfully, and
/// omitted otherwise so partial constraints are never emitted.
#[must_use]
pub fn model_map_schemars_for<K: schemars::JsonSchema, V: schemars::JsonSchema>(
    min_entries: usize,
    max_entries: usize,
    generator: &mut SchemarsGenerator,
) -> JsonSchemaVal {
    model_map_schemars_for_impl(
        min_entries,
        max_entries,
        &K::schema_id(),
        &mut SchemarsGenerator::subschema_for::<K>,
        &mut K::json_schema,
        &mut SchemarsGenerator::subschema_for::<V>,
        generator,
    )
}

fn total_map_schema_name<K: ClosedSet, V: schemars::JsonSchema>() -> Cow<'static, str> {
    Cow::Owned(alloc::format!(
        "TotalMap_for_{}_and_{}",
        core::any::type_name::<K>(),
        V::schema_name()
    ))
}

fn total_map_schema_id<K: ClosedSet, V: schemars::JsonSchema>() -> Cow<'static, str> {
    Cow::Owned(alloc::format!("verin::TotalMap<{}, {}>", type_schema_id::<K>(), V::schema_id()))
}

fn total_map_json_schema<K: ClosedSet, V: schemars::JsonSchema>(
    generator: &mut SchemarsGenerator,
) -> JsonSchemaVal {
    let val_schema = generator.subschema_for::<V>();
    let members = K::members();
    let mut properties = Map::with_capacity(members.len());
    let mut required = Vec::with_capacity(members.len());
    for &member in members {
        let key = member.as_str();
        properties.insert(String::from(key), Value::from(val_schema.clone()));
        required.push(Value::String(String::from(key)));
    }
    let mut obj = Map::new();
    obj.insert(String::from("type"), Value::from("object"));
    obj.insert(String::from("properties"), Value::Object(properties));
    obj.insert(String::from("required"), Value::Array(required));
    obj.insert(String::from("additionalProperties"), Value::Bool(false));
    JsonSchemaVal::from(obj)
}

#[cfg(not(all(feature = "verus", verus_keep_ghost)))]
impl<K: ClosedSet, V: schemars::JsonSchema> schemars::JsonSchema for TotalMap<K, V> {
    fn schema_name() -> Cow<'static, str> {
        total_map_schema_name::<K, V>()
    }

    fn schema_id() -> Cow<'static, str> {
        total_map_schema_id::<K, V>()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut SchemarsGenerator) -> JsonSchemaVal {
        total_map_json_schema::<K, V>(generator)
    }
}

#[cfg(all(feature = "verus", verus_keep_ghost))]
impl<K: ClosedSet + VerusClosedSet, V: schemars::JsonSchema> schemars::JsonSchema
    for TotalMap<K, V>
{
    fn schema_name() -> Cow<'static, str> {
        total_map_schema_name::<K, V>()
    }

    fn schema_id() -> Cow<'static, str> {
        total_map_schema_id::<K, V>()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut SchemarsGenerator) -> JsonSchemaVal {
        total_map_json_schema::<K, V>(generator)
    }
}

/// Build the subschema for a model field inferred from its getter closure so
/// macro-generated schema impls never need to repeat the field's written type.
#[must_use]
pub fn field_schemars<M, T: schemars::JsonSchema>(
    _field: fn(&M) -> &T,
    generator: &mut SchemarsGenerator,
) -> JsonSchemaVal {
    generator.subschema_for::<T>()
}

/// Build the JSON Schema for a constrained model field inferred from its getter.
#[must_use]
pub fn field_rule_schemars<P: FieldSchema<T>, M, T>(_field: fn(&M) -> &T) -> JsonSchemaVal {
    schema_to_schemars(&P::field_schema())
}

/// Describes a model field of type `T` constrained by `Self`.
///
/// Implemented automatically for every `PredicateSchema<T>`, plus for
/// `StrRule<P>` on `Box<str>` and `Cow<'_, str>` so `StrRule::<P>::schema()`
/// remains unambiguous for `String`.
pub trait FieldSchema<T> {
    /// Return the schema for the constrained field.
    fn field_schema() -> Schema;
}

impl<T, P: PredicateSchema<T>> FieldSchema<T> for P {
    fn field_schema() -> Schema {
        P::schema()
    }
}

impl<P: StrSchemaOf> FieldSchema<Box<str>> for StrRule<P> {
    fn field_schema() -> Schema {
        Self::schema()
    }
}

impl<P: StrSchemaOf> FieldSchema<Cow<'_, str>> for StrRule<P> {
    fn field_schema() -> Schema {
        Self::schema()
    }
}

/// Build the bounded array JSON Schema for a sequence model field inferred from
/// its getter.
#[must_use]
pub fn field_seq_schemars<M, T: SeqCarrier<Elem: schemars::JsonSchema>>(
    _field: fn(&M) -> &T,
    min_items: usize,
    max_items: usize,
    generator: &mut SchemarsGenerator,
) -> JsonSchemaVal {
    model_seq_schemars(min_items, max_items, generator.subschema_for::<T::Elem>())
}

/// Build the bounded object JSON Schema for a map model field inferred from its
/// getter.
#[must_use]
pub fn field_map_schemars<M, T>(
    _field: fn(&M) -> &T,
    min_entries: usize,
    max_entries: usize,
    generator: &mut SchemarsGenerator,
) -> JsonSchemaVal
where
    T: MapCarrier<Key: schemars::JsonSchema, Value: schemars::JsonSchema>,
{
    model_map_schemars_for::<T::Key, T::Value>(min_entries, max_entries, generator)
}

/// Build a bounded JSON Schema object for a map carrier (`BTreeMap<K, V>`)
/// carrying `minProperties`, `maxProperties`, `additionalProperties` for the
/// value schema, and `propertyNames` derived from the recursion-safe key schema.
///
/// `propertyNames` follows an exact-or-drop contract: it is emitted only when
/// every validation constraint on the key schema translates faithfully
/// (string schemas, self-contained string unions, plain `bool`, and integer
/// schemas with exact bounds, `const`/`enum`, or exact `not` exclusions), and
/// omitted otherwise rather than emitting partial constraints.
#[must_use]
pub fn model_map_schemars(
    min_entries: usize,
    max_entries: usize,
    key_schema: &JsonSchemaVal,
    defs: &Map<String, Value>,
    val_schema: JsonSchemaVal,
) -> JsonSchemaVal {
    model_map_schemars_with_prefix(
        min_entries,
        max_entries,
        key_schema,
        defs,
        "#/$defs/",
        false,
        val_schema,
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod schema_to_schemars {
        use alloc::string::String;
        use alloc::vec;

        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::schema_to_schemars;
        use crate::algebra::{CharSet, Schema};

        fn into_object(val: JsonSchemaVal) -> Option<Map<String, Value>> {
            match Value::from(val) {
                Value::Object(obj) => Some(obj),
                _ => None,
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn maps_empty_opaque_numeric_closed_set_seq_and_map_schemas() {
            assert_eq!(schema_to_schemars(&Schema::Empty), JsonSchemaVal::from(false));
            assert_eq!(schema_to_schemars(&Schema::Opaque), JsonSchemaVal::from(true));
            assert!(into_object(JsonSchemaVal::from(false)).is_none());

            let int_obj =
                into_object(schema_to_schemars(&Schema::IntInterval { min: -10, max: 42 }))
                    .unwrap();
            assert_eq!(int_obj.get("type"), Some(&Value::from("integer")));
            assert_eq!(int_obj.get("minimum"), Some(&Value::from(-10_i64)));
            assert_eq!(int_obj.get("maximum"), Some(&Value::from(42_i64)));

            let nz_obj =
                into_object(schema_to_schemars(&Schema::NonZeroIntInterval { min: -10, max: 42 }))
                    .unwrap();
            assert_eq!(nz_obj.get("type"), Some(&Value::from("integer")));
            assert_eq!(nz_obj.get("minimum"), Some(&Value::from(-10_i64)));
            assert_eq!(nz_obj.get("maximum"), Some(&Value::from(42_i64)));
            assert_eq!(nz_obj.get("not").and_then(|v| v.get("const")), Some(&Value::from(0_i64)));

            // Exact integer precision above 2^53 (i64 and u64) + i128 fallback.
            let big_u64 = into_object(schema_to_schemars(&Schema::IntInterval {
                min: 9_007_199_254_740_993,
                max: i128::from(u64::MAX),
            }))
            .unwrap();
            assert_eq!(big_u64.get("minimum"), Some(&Value::from(9_007_199_254_740_993_i64)));
            assert_eq!(big_u64.get("maximum"), Some(&Value::from(u64::MAX)));

            let full_i128 = into_object(schema_to_schemars(&Schema::IntInterval {
                min: i128::MIN,
                max: i128::MAX,
            }))
            .unwrap();
            assert!(full_i128.get("minimum").and_then(Value::as_f64).is_some());
            assert!(full_i128.get("maximum").and_then(Value::as_f64).is_some());

            // Outward rounding for i128 bounds outside i64::MIN..=u64::MAX (never rejects valid endpoints).
            let pos_outward = into_object(schema_to_schemars(&Schema::IntInterval {
                min: 18_446_744_073_709_553_665_i128, // 2^64 + 2049 -> rounds down to 2^64
                max: 18_446_744_073_709_553_663_i128, // 2^64 + 2047 -> rounds up to 2^64 + 4096
            }))
            .unwrap();
            assert_eq!(
                pos_outward.get("minimum").and_then(Value::as_f64),
                Some(18_446_744_073_709_551_616.0_f64)
            );
            assert_eq!(
                pos_outward.get("maximum").and_then(Value::as_f64),
                Some(18_446_744_073_709_555_712.0_f64)
            );
            let neg_outward = into_object(schema_to_schemars(&Schema::IntInterval {
                min: -9_223_372_036_854_776_831_i128, // -(2^63 + 1023) -> rounds down to -(2^63 + 2048)
                max: -9_223_372_036_854_776_833_i128, // -(2^63 + 1025) -> rounds up to -2^63
            }))
            .unwrap();
            assert_eq!(
                neg_outward.get("minimum").and_then(Value::as_f64),
                Some(-9_223_372_036_854_777_856.0_f64)
            );
            assert_eq!(
                neg_outward.get("maximum").and_then(Value::as_f64),
                Some(-9_223_372_036_854_775_808.0_f64)
            );
            // Exact power-of-2 i128 bounds outside i64::MIN..=u64::MAX leave `f` unchanged in both directions.
            let exact_pow2 = into_object(schema_to_schemars(&Schema::IntInterval {
                min: 1_i128 << 65,
                max: 1_i128 << 66,
            }))
            .unwrap();
            assert_eq!(
                exact_pow2.get("minimum").and_then(Value::as_f64),
                Some(36_893_488_147_419_103_232.0_f64)
            );
            assert_eq!(
                exact_pow2.get("maximum").and_then(Value::as_f64),
                Some(73_786_976_294_838_206_464.0_f64)
            );
            // High positive i128::MAX as minimum steps down below 2^127.
            let near_max = into_object(schema_to_schemars(&Schema::IntInterval {
                min: i128::MAX,
                max: i128::MAX,
            }))
            .unwrap();
            assert!(
                near_max.get("minimum").and_then(Value::as_f64).unwrap()
                    < near_max.get("maximum").and_then(Value::as_f64).unwrap()
            );

            let flt_obj =
                into_object(schema_to_schemars(&Schema::FloatInterval { min: 0.25, max: 1.5 }))
                    .unwrap();
            assert_eq!(flt_obj.get("type"), Some(&Value::from("number")));
            assert_eq!(flt_obj.get("minimum"), Some(&Value::from(0.25)));
            assert_eq!(flt_obj.get("maximum"), Some(&Value::from(1.5)));

            let f32_obj = into_object(schema_to_schemars(&Schema::Float32Interval {
                min: 0.1_f32,
                max: 1.0,
            }))
            .unwrap();
            assert_eq!(f32_obj.get("type"), Some(&Value::from("number")));
            assert_eq!(f32_obj.get("minimum"), Some(&Value::from(0.1)));
            assert_eq!(f32_obj.get("maximum"), Some(&Value::from(1.0)));

            let cs_obj = into_object(schema_to_schemars(&Schema::ClosedSet {
                variants: vec!["free", "pro"],
                opaque: false,
            }))
            .unwrap();
            assert_eq!(cs_obj.get("type"), Some(&Value::from("string")));
            assert_eq!(
                cs_obj.get("enum"),
                Some(&Value::Array(vec![
                    Value::String("free".into()),
                    Value::String("pro".into()),
                ]))
            );

            let seq_obj = into_object(schema_to_schemars(&Schema::Seq {
                min_items: 1,
                max_items: Some(5),
                unique_items: true,
            }))
            .unwrap();
            assert_eq!(seq_obj.get("type"), Some(&Value::from("array")));
            assert_eq!(seq_obj.get("minItems"), Some(&Value::from(1)));
            assert_eq!(seq_obj.get("maxItems"), Some(&Value::from(5)));
            assert_eq!(seq_obj.get("uniqueItems"), None);

            let seq_u = into_object(schema_to_schemars(&Schema::Seq {
                min_items: 0,
                max_items: None,
                unique_items: false,
            }))
            .unwrap();
            assert_eq!(seq_u.get("maxItems"), None);
            assert_eq!(seq_u.get("uniqueItems"), None);

            let map_obj = into_object(schema_to_schemars(&Schema::Map {
                min_entries: 2,
                max_entries: Some(8),
            }))
            .unwrap();
            assert_eq!(map_obj.get("type"), Some(&Value::from("object")));
            assert_eq!(map_obj.get("minProperties"), Some(&Value::from(2)));
            assert_eq!(map_obj.get("maxProperties"), Some(&Value::from(8)));

            let map_u =
                into_object(schema_to_schemars(&Schema::Map { min_entries: 0, max_entries: None }))
                    .unwrap();
            assert_eq!(map_u.get("maxProperties"), None);

            // Large 64-bit counts must not saturate at u32::MAX.
            #[cfg(target_pointer_width = "64")]
            {
                let big = usize::try_from(u64::from(u32::MAX) + 1).unwrap();
                let big_seq = into_object(schema_to_schemars(&Schema::Seq {
                    min_items: big,
                    max_items: Some(big + 5),
                    unique_items: false,
                }))
                .unwrap();
                assert_eq!(big_seq.get("minItems"), Some(&Value::from(big)));
                assert_eq!(big_seq.get("maxItems"), Some(&Value::from(big + 5)));
                let big_map = into_object(schema_to_schemars(&Schema::Map {
                    min_entries: big,
                    max_entries: Some(big + 3),
                }))
                .unwrap();
                assert_eq!(big_map.get("minProperties"), Some(&Value::from(big)));
                assert_eq!(big_map.get("maxProperties"), Some(&Value::from(big + 3)));
            }
        }

        #[test]
        fn maps_string_schemas_across_ascii_unicode_and_bound_combinations() {
            // Non-ASCII charset derives sound char bounds from UTF-8 byte limits (1..=4 bytes/char).
            let u_obj = into_object(schema_to_schemars(&Schema::Str {
                min_chars: 2,
                max_chars: Some(6),
                min_bytes: 10,
                max_bytes: Some(4),
                charset: CharSet::ANY,
                opaque: false,
            }))
            .unwrap();
            assert_eq!(u_obj.get("type"), Some(&Value::from("string")));
            assert_eq!(u_obj.get("minLength"), Some(&Value::from(3)));
            assert_eq!(u_obj.get("maxLength"), Some(&Value::from(4)));
            assert_eq!(u_obj.get("pattern"), None);

            // Non-ASCII-only charset (min_bpc = 2) halves max_bytes and emits negated ASCII pattern.
            let non_ascii = CharSet { ascii_mask: 0, allow_non_ascii: true };
            let na_obj = into_object(schema_to_schemars(&Schema::Str {
                min_chars: 0,
                max_chars: None,
                min_bytes: 5,
                max_bytes: Some(5),
                charset: non_ascii,
                opaque: false,
            }))
            .unwrap();
            assert_eq!(na_obj.get("minLength"), Some(&Value::from(2)));
            assert_eq!(na_obj.get("maxLength"), Some(&Value::from(2)));
            assert_eq!(na_obj.get("pattern"), Some(&Value::from("^[^\0-\x7f]*$")));

            // `eff_min >= max_bytes && max_bytes > 0` forces every char to be 1-byte ASCII.
            let forced_ascii = into_object(schema_to_schemars(&Schema::Str {
                min_chars: 2,
                max_chars: Some(2),
                min_bytes: 2,
                max_bytes: Some(2),
                charset: CharSet::ANY,
                opaque: false,
            }))
            .unwrap();
            assert_eq!(forced_ascii.get("minLength"), Some(&Value::from(2)));
            assert_eq!(forced_ascii.get("maxLength"), Some(&Value::from(2)));
            assert_eq!(forced_ascii.get("pattern"), Some(&Value::from("^[\0-\x7f]*$")));

            // `eff_min == 0 && max_bytes == Some(0)` does NOT force an ASCII-only pattern.
            let zero_max = into_object(schema_to_schemars(&Schema::Str {
                min_chars: 0,
                max_chars: Some(0),
                min_bytes: 0,
                max_bytes: Some(0),
                charset: CharSet::ANY,
                opaque: false,
            }))
            .unwrap();
            assert_eq!(zero_max.get("minLength"), Some(&Value::from(0)));
            assert_eq!(zero_max.get("maxLength"), Some(&Value::from(0)));
            assert_eq!(zero_max.get("pattern"), None);

            // ASCII charset reconciles char and byte bounds for all 4 Option pairs.
            for (max_chars, max_bytes, expected_max) in [
                (Some(5), Some(3), Some(Value::from(3))),
                (Some(3), Some(5), Some(Value::from(3))),
                (Some(7), None, Some(Value::from(7))),
                (None, Some(9), Some(Value::from(9))),
                (None, None, None),
            ] {
                let obj = into_object(schema_to_schemars(&Schema::Str {
                    min_chars: 1,
                    max_chars,
                    min_bytes: 3,
                    max_bytes,
                    charset: CharSet::ASCII_DIGIT,
                    opaque: false,
                }))
                .unwrap();
                assert_eq!(obj.get("minLength"), Some(&Value::from(3)));
                assert_eq!(obj.get("maxLength"), expected_max.as_ref());
                assert_eq!(obj.get("pattern"), Some(&Value::from("^[0-9]*$")));
            }

            // Empty charset clamps maxLength to 0 (admitting only "").
            let empty_cs = into_object(schema_to_schemars(&Schema::Str {
                min_chars: 0,
                max_chars: Some(5),
                min_bytes: 0,
                max_bytes: None,
                charset: CharSet::EMPTY,
                opaque: false,
            }))
            .unwrap();
            assert_eq!(empty_cs.get("minLength"), Some(&Value::from(0)));
            assert_eq!(empty_cs.get("maxLength"), Some(&Value::from(0)));
            assert_eq!(empty_cs.get("pattern"), None);
        }
    }

    mod str_discrete_lens_schemars {
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::str_discrete_lens_schemars;
        use crate::algebra::{CharSet, Schema};

        #[test]
        fn handles_empty_non_object_singleton_and_multi_length_schemas() {
            let hex_schema = Schema::Str {
                min_chars: 40,
                max_chars: Some(64),
                min_bytes: 40,
                max_bytes: Some(64),
                charset: CharSet::ASCII_HEX_DIGIT,
                opaque: false,
            };
            assert_eq!(str_discrete_lens_schemars(&hex_schema, &[]), JsonSchemaVal::from(false));
            assert_eq!(
                str_discrete_lens_schemars(&Schema::Opaque, &[2, 4]),
                JsonSchemaVal::from(true)
            );
            assert_eq!(
                str_discrete_lens_schemars(&Schema::Empty, &[2, 4]),
                JsonSchemaVal::from(false)
            );

            let single = Value::from(str_discrete_lens_schemars(&hex_schema, &[40]));
            let s_obj = single.as_object().unwrap();
            assert_eq!(s_obj.get("type"), Some(&Value::from("string")));
            assert_eq!(s_obj.get("minLength"), Some(&Value::from(40)));
            assert_eq!(s_obj.get("maxLength"), Some(&Value::from(40)));
            assert_eq!(s_obj.get("pattern"), Some(&Value::from("^[0-9A-Fa-f]*$")));
            assert_eq!(s_obj.get("anyOf"), None);

            let multi = Value::from(str_discrete_lens_schemars(&hex_schema, &[40, 64]));
            let m_obj = multi.as_object().unwrap();
            assert_eq!(m_obj.get("type"), Some(&Value::from("string")));
            assert_eq!(m_obj.get("minLength"), None);
            assert_eq!(m_obj.get("maxLength"), None);
            assert_eq!(m_obj.get("pattern"), Some(&Value::from("^[0-9A-Fa-f]*$")));
            let branches = m_obj.get("anyOf").unwrap().as_array().unwrap();
            assert_eq!(branches.len(), 2);
            assert_eq!(branches[0]["minLength"], Value::from(40));
            assert_eq!(branches[0]["maxLength"], Value::from(40));
            assert_eq!(branches[1]["minLength"], Value::from(64));
            assert_eq!(branches[1]["maxLength"], Value::from(64));

            // Base schema bounds filter out disallowed discrete lengths (e.g. normal_relative_path min 1).
            let path_base = Schema::Str {
                min_chars: 1,
                max_chars: Some(4),
                min_bytes: 1,
                max_bytes: Some(4),
                charset: CharSet::ASCII_LOWERCASE,
                opaque: true,
            };
            let narrowed = Value::from(str_discrete_lens_schemars(&path_base, &[0, 2, 10]));
            assert_eq!(narrowed["minLength"], Value::from(2));
            assert_eq!(narrowed["maxLength"], Value::from(2));
            assert_eq!(narrowed.get("anyOf"), None);
            assert_eq!(
                str_discrete_lens_schemars(&path_base, &[0, 10]),
                JsonSchemaVal::from(false)
            );
        }
    }

    mod duration_domain_schemars {
        use serde_json::Value;

        use super::super::duration_domain_schemars;

        #[test]
        fn emits_closed_object_and_two_tuple_array_branches() {
            let val = Value::from(duration_domain_schemars());
            let any_of = val.as_object().unwrap().get("anyOf").unwrap().as_array().unwrap();
            assert_eq!(any_of.len(), 2);

            let obj = any_of[0].as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("object")));
            assert_eq!(obj.get("additionalProperties"), Some(&Value::from(false)));
            assert_eq!(
                obj.get("required"),
                Some(&Value::Array(alloc::vec![Value::from("secs"), Value::from("nanos")]))
            );
            let props = obj.get("properties").unwrap().as_object().unwrap();
            assert_eq!(props["secs"]["type"], Value::from("integer"));
            assert_eq!(props["secs"]["minimum"], Value::from(0_u64));
            assert_eq!(props["secs"]["maximum"], Value::from(u64::MAX));
            assert_eq!(props["nanos"]["type"], Value::from("integer"));
            assert_eq!(props["nanos"]["minimum"], Value::from(0_u64));
            assert_eq!(props["nanos"]["maximum"], Value::from(u32::MAX));

            let seq = any_of[1].as_object().unwrap();
            assert_eq!(seq.get("type"), Some(&Value::from("array")));
            assert_eq!(seq.get("minItems"), Some(&Value::from(2_u64)));
            assert_eq!(seq.get("maxItems"), Some(&Value::from(2_u64)));
            assert_eq!(seq.get("items"), Some(&Value::from(false)));
            let prefix = seq.get("prefixItems").unwrap().as_array().unwrap();
            assert_eq!(prefix.len(), 2);
            assert_eq!(prefix[0]["maximum"], Value::from(u64::MAX));
            assert_eq!(prefix[1]["maximum"], Value::from(u32::MAX));
        }
    }

    mod decimal_domain_schemars {
        use serde_json::Value;

        use super::super::decimal_domain_schemars;

        #[test]
        fn emits_string_or_number_type_union() {
            let val = Value::from(decimal_domain_schemars());
            let obj = val.as_object().unwrap();
            assert_eq!(
                obj.get("type"),
                Some(&Value::Array(alloc::vec![Value::from("string"), Value::from("number")]))
            );
        }
    }

    mod singleton_date_field_schemars {
        use serde_json::Value;

        use super::super::singleton_date_field_schemars;
        use crate::boundary::date::ymd_to_ce_days;

        #[test]
        fn formats_negative_four_digit_and_extended_years_with_rfc3339_format_guard() {
            let cases = [
                (ymd_to_ce_days(-10_000, 1, 1).unwrap(), "-10000-01-01", false),
                (ymd_to_ce_days(-1, 12, 31).unwrap(), "-0001-12-31", false),
                (ymd_to_ce_days(0, 1, 1).unwrap(), "0000-01-01", true),
                (ymd_to_ce_days(1900, 3, 1).unwrap(), "1900-03-01", true),
                (ymd_to_ce_days(2000, 2, 29).unwrap(), "2000-02-29", true),
                (ymd_to_ce_days(2024, 2, 29).unwrap(), "2024-02-29", true),
                (ymd_to_ce_days(2025, 3, 1).unwrap(), "2025-03-01", true),
                (ymd_to_ce_days(9999, 12, 31).unwrap(), "9999-12-31", true),
                (ymd_to_ce_days(10_000, 1, 1).unwrap(), "+10000-01-01", false),
            ];
            for (ce, expected_iso, expect_format) in cases {
                let val = Value::from(singleton_date_field_schemars(ce));
                let obj = val.as_object().unwrap();
                assert_eq!(obj.get("type"), Some(&Value::from("string")));
                assert_eq!(obj.get("const"), Some(&Value::from(expected_iso)));
                let expected_fmt = expect_format.then(|| Value::from("date"));
                assert_eq!(obj.get("format"), expected_fmt.as_ref());
                #[cfg(feature = "chrono")]
                {
                    let nd = chrono::NaiveDate::from_num_days_from_ce_opt(ce).unwrap();
                    let wire = serde_json::to_string(&nd).unwrap();
                    assert_eq!(wire, serde_json::to_string(expected_iso).unwrap());
                }
            }
        }
    }

    mod model_object_schemars {
        use alloc::string::String;
        use alloc::vec;

        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_object_schemars;

        #[test]
        fn builds_closed_object_with_required_fields() {
            let val = Value::from(model_object_schemars(&[
                ("a", JsonSchemaVal::from(true)),
                ("b", JsonSchemaVal::from(false)),
            ]));
            let obj = val.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("object")));
            assert_eq!(obj.get("additionalProperties"), Some(&Value::from(false)));
            assert_eq!(
                obj.get("required"),
                Some(&Value::Array(vec![
                    Value::String(String::from("a")),
                    Value::String(String::from("b")),
                ]))
            );
            let props = obj["properties"].as_object().unwrap();
            assert_eq!(props.get("a"), Some(&Value::from(true)));
            assert_eq!(props.get("b"), Some(&Value::from(false)));
        }
    }

    mod date_field_schemars {
        use serde_json::Value;

        use super::super::date_field_schemars;

        #[test]
        fn builds_iso_date_string_schema() {
            let val = Value::from(date_field_schemars());
            let obj = val.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("string")));
            assert_eq!(obj.get("format"), Some(&Value::from("date")));
            assert_eq!(
                obj.get("pattern"),
                Some(&Value::from(r"^[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$"))
            );
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version_schemars {
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::uuid_version_schemars;

        #[test]
        fn builds_rfc9562_uuid_schema_with_version_and_variant_pattern() {
            const BUILDERS: [(u8, fn() -> JsonSchemaVal); 7] = [
                (1, uuid_version_schemars::<1>),
                (3, uuid_version_schemars::<3>),
                (4, uuid_version_schemars::<4>),
                (5, uuid_version_schemars::<5>),
                (6, uuid_version_schemars::<6>),
                (7, uuid_version_schemars::<7>),
                (8, uuid_version_schemars::<8>),
            ];
            for (v, build) in BUILDERS {
                let val = Value::from(build());
                let obj = val.as_object().unwrap();
                assert_eq!(obj.get("type"), Some(&Value::from("string")));
                assert_eq!(obj.get("format"), Some(&Value::from("uuid")));
                assert_eq!(obj.get("minLength"), Some(&Value::from(36)));
                assert_eq!(obj.get("maxLength"), Some(&Value::from(36)));
                let pat = obj.get("pattern").unwrap().as_str().unwrap();
                assert!(pat.contains(&alloc::format!("-{v}[0-9a-fA-F]{{3}}-[89abAB]")));
            }
        }
    }

    mod model_schema_guarded {
        use alloc::borrow::Cow;
        use alloc::string::String;

        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::{SchemarsGenerator, model_schema_guarded};

        struct DummyNode;

        impl schemars::JsonSchema for DummyNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("DummyNode")
            }

            fn json_schema(generator: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(generator, |g| {
                    let inner = Self::json_schema(g);
                    let mut obj = Map::new();
                    obj.insert(String::from("type"), Value::from("object"));
                    obj.insert(String::from("self_ref"), Value::from(inner));
                    JsonSchemaVal::from(obj)
                })
            }
        }

        struct DirectSubNode;

        impl schemars::JsonSchema for DirectSubNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("DirectSubNode")
            }

            fn json_schema(generator: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(generator, |g| {
                    let sub = g.subschema_for::<Self>();
                    let direct_again = Self::json_schema(g);
                    let mut obj = Map::new();
                    obj.insert(String::from("type"), Value::from("object"));
                    obj.insert(String::from("sub"), Value::from(sub));
                    obj.insert(String::from("again"), Value::from(direct_again));
                    JsonSchemaVal::from(obj)
                })
            }
        }

        struct CollidingNever;

        impl schemars::JsonSchema for CollidingNever {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("DirectSubNode")
            }

            fn schema_id() -> Cow<'static, str> {
                Cow::Borrowed("verin_core::tests::CollidingNever")
            }

            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::from(false)
            }
        }

        struct NestedProbeNode;

        impl schemars::JsonSchema for NestedProbeNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("DirectSubNode")
            }

            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(g, |outer_g| {
                    let mut inner_g = SchemarsGenerator::new(outer_g.settings().clone());
                    let inner_ref = model_schema_guarded::<Self>(&mut inner_g, |ig| {
                        let sub = ig.subschema_for::<Self>();
                        let mut m = Map::new();
                        m.insert(String::from("sub"), Value::from(sub));
                        JsonSchemaVal::from(m)
                    });
                    let mut obj = Map::new();
                    obj.insert(String::from("type"), Value::from("object"));
                    obj.insert(String::from("inner"), Value::from(inner_ref));
                    JsonSchemaVal::from(obj)
                })
            }
        }

        #[test]
        fn breaks_root_and_defs_reentrant_cycles_and_cleans_sentinel() {
            // Root schema generation returns `#` with empty definitions.
            let root =
                Value::from(SchemarsGenerator::default().into_root_schema_for::<DummyNode>());
            assert_eq!(root["self_ref"]["$ref"], Value::from("#"));
            assert!(root.get("$defs").is_none());

            // Direct entry (e.g. map-key call) allocates & backfills its own `$defs` entry.
            let mut direct_gen = SchemarsGenerator::default();
            let direct_dummy =
                Value::from(<DummyNode as schemars::JsonSchema>::json_schema(&mut direct_gen));
            assert_eq!(direct_dummy["self_ref"]["$ref"], Value::from("#/$defs/DummyNode"));
            assert_eq!(direct_gen.definitions()["DummyNode"]["type"], Value::from("object"));
            assert_eq!(direct_gen.definitions().len(), 1);

            // `inline_subschemas = true` direct re-entry needs a definition too.
            let mut inline_gen = schemars::generate::SchemaSettings::default()
                .with(|s| s.inline_subschemas = true)
                .into_generator();
            let inlined =
                Value::from(<DummyNode as schemars::JsonSchema>::json_schema(&mut inline_gen));
            assert_eq!(inlined["self_ref"]["$ref"], Value::from("#/$defs/DummyNode"));

            let mut defs_gen = SchemarsGenerator::default();
            let sub = Value::from(defs_gen.subschema_for::<DummyNode>());
            assert_eq!(sub["$ref"], Value::from("#/$defs/DummyNode"));
            assert_eq!(
                defs_gen.definitions()["DummyNode"]["self_ref"]["$ref"],
                Value::from("#/$defs/DummyNode")
            );
            assert_eq!(defs_gen.definitions().len(), 1);

            // Direct entry followed by nested `subschema_for::<Self>()` backfills `$defs`
            // with the concrete schema instead of leaving a self-referential `$ref`.
            let mut backfill_gen = SchemarsGenerator::default();
            let direct = Value::from(<DirectSubNode as schemars::JsonSchema>::json_schema(
                &mut backfill_gen,
            ));
            assert_eq!(direct["type"], Value::from("object"));
            assert_eq!(direct["sub"]["$ref"], Value::from("#/$defs/DirectSubNode"));
            assert_eq!(direct["again"]["$ref"], Value::from("#/$defs/DirectSubNode"));
            assert_eq!(backfill_gen.definitions()["DirectSubNode"]["type"], Value::from("object"));
            assert_eq!(backfill_gen.definitions().len(), 1);

            // Completed `false` sibling with the same display name (`DirectSubNode`) is
            // never mistaken for `DirectSubNode`, and custom `definitions_path` is honored.
            let mut collide_gen = schemars::generate::SchemaSettings::draft07().into_generator();
            let never_ref = Value::from(collide_gen.subschema_for::<CollidingNever>());
            assert_eq!(never_ref["$ref"], Value::from("#/definitions/DirectSubNode"));
            let col =
                Value::from(<DirectSubNode as schemars::JsonSchema>::json_schema(&mut collide_gen));
            assert_eq!(col["sub"]["$ref"], Value::from("#/definitions/DirectSubNode2"));
            assert_eq!(col["again"]["$ref"], Value::from("#/definitions/DirectSubNode2"));
            assert_eq!(collide_gen.definitions()["DirectSubNode"], Value::Bool(false));
            assert_eq!(collide_gen.definitions()["DirectSubNode2"]["type"], Value::from("object"));

            // S15-10 (L128): nested independent `SchemarsGenerator` on the same thread
            // must not overwrite outer `$defs` slots even when expanding the same `schema_id`.
            let mut iso_gen = SchemarsGenerator::default();
            drop(iso_gen.subschema_for::<CollidingNever>());
            drop(iso_gen.subschema_for::<NestedProbeNode>());
            assert_eq!(iso_gen.definitions()["DirectSubNode"], Value::Bool(false));
            assert_eq!(iso_gen.definitions()["DirectSubNode2"]["type"], Value::from("object"));
        }
    }

    mod field_schemars {
        use serde_json::json;

        use super::super::{SchemarsGenerator, field_schemars};

        #[test]
        fn describes_borrowed_field_type() {
            let own: fn(&bool) -> &bool = <bool as core::borrow::Borrow<bool>>::borrow;

            let schema = field_schemars(own, &mut SchemarsGenerator::default());

            assert_eq!(schema.as_value(), &json!({"type": "boolean"}));
        }
    }

    mod field_rule_schemars {
        use serde_json::json;

        use super::super::field_rule_schemars;
        use crate::primitive::Within;

        #[test]
        fn describes_rule_for_borrowed_field_type() {
            let own: fn(&u8) -> &u8 = <u8 as core::borrow::Borrow<u8>>::borrow;

            let schema = field_rule_schemars::<Within<2, 5>, _, _>(own);

            assert_eq!(schema.as_value(), &json!({"type": "integer", "minimum": 2, "maximum": 5}));
        }
    }

    mod field_seq_schemars {
        use alloc::vec::Vec;

        use serde_json::json;

        use super::super::{SchemarsGenerator, field_seq_schemars};

        #[test]
        fn describes_items_and_bounds() {
            type Row = Vec<bool>;
            let own: fn(&Row) -> &Row = <Row as core::borrow::Borrow<Row>>::borrow;

            let schema = field_seq_schemars(own, 1, 3, &mut SchemarsGenerator::default());

            assert_eq!(
                schema.as_value(),
                &json!({"type": "array", "minItems": 1, "maxItems": 3, "items": {"type": "boolean"}})
            );
        }
    }

    mod field_map_schemars {
        use alloc::collections::BTreeMap;
        use alloc::string::String;

        use serde_json::json;

        use super::super::{SchemarsGenerator, field_map_schemars};

        #[test]
        fn describes_values_and_bounds() {
            type Row = BTreeMap<String, bool>;
            let own: fn(&Row) -> &Row = <Row as core::borrow::Borrow<Row>>::borrow;

            let schema = field_map_schemars(own, 1, 3, &mut SchemarsGenerator::default());

            let schema = schema.as_value();
            assert_eq!(schema["additionalProperties"], json!({"type": "boolean"}));
            assert_eq!(
                (&schema["minProperties"], &schema["maxProperties"]),
                (&json!(1), &json!(3))
            );
        }
    }

    mod model_map_schemars_for {
        use alloc::borrow::Cow;
        use alloc::string::String;

        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::{SchemarsGenerator, model_map_schemars_for, model_schema_guarded};

        struct Draft7Key;
        impl schemars::JsonSchema for Draft7Key {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("Draft7Key")
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                let mut obj = Map::new();
                obj.insert(String::from("type"), Value::from("integer"));
                obj.insert(String::from("minimum"), Value::from(2));
                obj.insert(String::from("maximum"), Value::from(4));
                JsonSchemaVal::from(obj)
            }
        }

        struct RecMapKey;
        impl schemars::JsonSchema for RecMapKey {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("RecMapKey")
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(g, |g| model_map_schemars_for::<Self, u8>(0, 2, g))
            }
        }

        struct BoxedRecMapKey;
        impl schemars::JsonSchema for BoxedRecMapKey {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("BoxedRecMapKey")
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(g, |g| {
                    model_map_schemars_for::<alloc::boxed::Box<Self>, u8>(0, 2, g)
                })
            }
        }

        fn borrowed_key_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
            model_map_schemars_for::<&str, u8>(0, 4, g)
        }

        struct UninhabitedKey;
        impl schemars::JsonSchema for UninhabitedKey {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("UninhabitedKey")
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::from(false)
            }
        }

        struct ExternalRecKey;
        impl schemars::JsonSchema for ExternalRecKey {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("ExternalRecKey")
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                let mut str_branch = Map::new();
                str_branch.insert(String::from("type"), Value::from("string"));
                let map_branch = Value::from(model_map_schemars_for::<Self, u8>(0, 2, g));
                let mut out = Map::new();
                out.insert(
                    String::from("oneOf"),
                    Value::Array(alloc::vec![Value::Object(str_branch), map_branch]),
                );
                JsonSchemaVal::from(out)
            }
        }

        struct AliasKey<T>(core::marker::PhantomData<T>);
        impl<T: schemars::JsonSchema> schemars::JsonSchema for AliasKey<T> {
            fn schema_name() -> Cow<'static, str> {
                Cow::Owned(alloc::format!("AliasKey_{}", T::schema_name()))
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                g.subschema_for::<T>()
            }
        }

        struct ArrayOrNeverRef;
        impl schemars::JsonSchema for ArrayOrNeverRef {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("ArrayOrNeverRef")
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                let never = g.subschema_for::<UninhabitedKey>();
                let arr = serde_json::json!({"type": "array"});
                JsonSchemaVal::try_from(serde_json::json!({"anyOf": [arr, Value::from(never)]}))
                    .unwrap()
            }
        }

        struct ArrayOrNeverLit;
        impl schemars::JsonSchema for ArrayOrNeverLit {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("ArrayOrNeverLit")
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::try_from(serde_json::json!({"oneOf": [{"type": "array"}, false]}))
                    .unwrap()
            }
        }

        struct SiblingNode;
        impl schemars::JsonSchema for SiblingNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("CollidingNode")
            }
            fn schema_id() -> Cow<'static, str> {
                super::super::type_schema_id::<Self>()
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::try_from(serde_json::json!({
                    "type": "object",
                    "properties": {"n": {"type": "integer"}}
                }))
                .unwrap()
            }
        }

        struct RecursiveAliasNode;
        impl schemars::JsonSchema for RecursiveAliasNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("CollidingNode")
            }
            fn schema_id() -> Cow<'static, str> {
                super::super::type_schema_id::<Self>()
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(g, |g| {
                    model_map_schemars_for::<AliasKey<Self>, u8>(0, 2, g)
                })
            }
        }

        struct SharedInt;
        impl schemars::JsonSchema for SharedInt {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("SharedCollide")
            }
            fn schema_id() -> Cow<'static, str> {
                super::super::type_schema_id::<Self>()
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::try_from(serde_json::json!({"type": "integer"})).unwrap()
            }
        }

        struct SharedStr;
        impl schemars::JsonSchema for SharedStr {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("SharedCollide")
            }
            fn schema_id() -> Cow<'static, str> {
                super::super::type_schema_id::<Self>()
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::try_from(serde_json::json!({"type": "string"})).unwrap()
            }
        }

        struct StrOrNeverUnion;
        impl schemars::JsonSchema for StrOrNeverUnion {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("StrOrNeverUnion")
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                let never = g.subschema_for::<UninhabitedKey>();
                let s = g.subschema_for::<SharedStr>();
                JsonSchemaVal::try_from(serde_json::json!({
                    "type": "string",
                    "anyOf": [Value::from(never), Value::from(s)]
                }))
                .unwrap()
            }
        }

        #[test]
        fn emits_bounded_map_schema_directly_from_generator() {
            let mut generator = SchemarsGenerator::default();
            let val = Value::from(model_map_schemars_for::<u8, bool>(1, 4, &mut generator));
            assert_eq!(val["type"], Value::from("object"));
            assert_eq!(val["minProperties"], Value::from(1));
            assert_eq!(val["maxProperties"], Value::from(4));
            assert_eq!(val["additionalProperties"]["type"], Value::from("boolean"));
            assert_eq!(val["propertyNames"]["type"], Value::from("string"));

            let mut draft7 = schemars::generate::SchemaSettings::draft07().into_generator();
            let d7 = Value::from(model_map_schemars_for::<Draft7Key, u8>(0, 4, &mut draft7));
            assert_eq!(
                d7["propertyNames"]["enum"],
                Value::Array(alloc::vec![Value::from("2"), Value::from("3"), Value::from("4")])
            );

            let mut custom = schemars::generate::SchemaSettings::openapi3().into_generator();
            drop(custom.subschema_for::<RecMapKey>());
            assert_eq!(custom.definitions()["RecMapKey"]["propertyNames"], Value::Bool(false));

            let root_rec = Value::from(
                schemars::generate::SchemaSettings::draft2020_12()
                    .into_generator()
                    .into_root_schema_for::<RecMapKey>(),
            );
            assert_eq!(root_rec["propertyNames"], Value::Bool(false));

            // Transparent delegates (`Box<RecMapKey>`) share `RecMapKey::schema_id()` and stay non-string-keyable.
            let boxed_rec = Value::from(
                schemars::generate::SchemaSettings::draft2020_12()
                    .into_generator()
                    .into_root_schema_for::<BoxedRecMapKey>(),
            );
            assert_eq!(boxed_rec["propertyNames"], Value::Bool(false));

            // Borrowed non-'static key compiles cleanly in `model_map_schemars_for`.
            let borrowed_map = Value::from(borrowed_key_schema(&mut SchemarsGenerator::default()));
            assert_eq!(borrowed_map["propertyNames"]["type"], Value::from("string"));

            // Completed uninhabited `false` key emits `propertyNames: false` even when referenced.
            let mut never_gen = SchemarsGenerator::default();
            let never_map =
                Value::from(model_map_schemars_for::<UninhabitedKey, u8>(0, 2, &mut never_gen));
            assert_eq!(never_map["propertyNames"], Value::Bool(false));

            // External recursive key with temporary `false` placeholder does not misclassify as `false`.
            let mut ext_gen = SchemarsGenerator::default();
            drop(ext_gen.subschema_for::<ExternalRecKey>());
            assert_eq!(
                ext_gen.definitions()["ExternalRecKey"]["oneOf"][1]["propertyNames"]["oneOf"][0]["type"],
                Value::from("string")
            );

            // S15-7 (L111): transparent alias to `false` and referenced `anyOf`/`oneOf` with
            // array + `false` branches emit `propertyNames: false`.
            let mut alias_never_gen = SchemarsGenerator::default();
            assert_eq!(
                Value::from(model_map_schemars_for::<AliasKey<UninhabitedKey>, u8>(
                    0,
                    2,
                    &mut alias_never_gen
                ))["propertyNames"],
                Value::Bool(false)
            );
            let mut union_ref_gen = SchemarsGenerator::default();
            assert_eq!(
                Value::from(model_map_schemars_for::<ArrayOrNeverRef, u8>(
                    0,
                    2,
                    &mut union_ref_gen
                ))["propertyNames"],
                Value::Bool(false)
            );
            let mut union_lit_gen = SchemarsGenerator::default();
            assert_eq!(
                Value::from(model_map_schemars_for::<ArrayOrNeverLit, u8>(
                    0,
                    2,
                    &mut union_lit_gen
                ))["propertyNames"],
                Value::Bool(false)
            );

            // S15-10 (L128): two same-named `Node` models with recursive `AliasKey` map key
            // isolate probe state and emit `propertyNames: false` under both refs and inline.
            let mut two_node_gen = SchemarsGenerator::default();
            drop(two_node_gen.subschema_for::<SiblingNode>());
            drop(two_node_gen.subschema_for::<RecursiveAliasNode>());
            assert_eq!(
                two_node_gen.definitions()["CollidingNode"]["properties"]["n"]["type"],
                Value::from("integer")
            );
            assert_eq!(
                two_node_gen.definitions()["CollidingNode2"]["propertyNames"],
                Value::Bool(false)
            );
            let inline_alias_root = Value::from(
                schemars::generate::SchemaSettings::draft2020_12()
                    .with(|s| s.inline_subschemas = true)
                    .into_generator()
                    .into_root_schema_for::<RecursiveAliasNode>(),
            );
            assert_eq!(inline_alias_root["propertyNames"], Value::Bool(false));

            // Non-false key probed via `probe_gen` never leaks `probe_gen`'s `$defs` names
            // back into `generator`'s `propertyNames`.
            let mut ns_gen = SchemarsGenerator::default();
            drop(ns_gen.subschema_for::<SharedInt>());
            let ns_map =
                Value::from(model_map_schemars_for::<StrOrNeverUnion, u8>(0, 2, &mut ns_gen));
            assert_eq!(
                ns_map["propertyNames"]["anyOf"][1]["$ref"],
                Value::from("#/$defs/SharedCollide2")
            );
        }
    }

    mod domain_seq_schemars_with_unique {
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::domain_seq_schemars_with_unique;

        #[test]
        fn emits_or_omits_unique_items_as_requested() {
            let unique = Value::from(domain_seq_schemars_with_unique(
                1,
                Some(4),
                true,
                JsonSchemaVal::from(true),
            ));
            let obj = unique.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("array")));
            assert_eq!(obj.get("minItems"), Some(&Value::from(1)));
            assert_eq!(obj.get("maxItems"), Some(&Value::from(4)));
            assert_eq!(obj.get("uniqueItems"), Some(&Value::from(true)));
            assert_eq!(obj.get("items"), Some(&Value::from(true)));

            let plain = Value::from(domain_seq_schemars_with_unique(
                0,
                None,
                false,
                JsonSchemaVal::from(false),
            ));
            let obj2 = plain.as_object().unwrap();
            assert_eq!(obj2.get("minItems"), Some(&Value::from(0)));
            assert_eq!(obj2.get("maxItems"), None);
            assert_eq!(obj2.get("uniqueItems"), None);
            assert_eq!(obj2.get("items"), Some(&Value::from(false)));
        }
    }

    mod domain_seq_schemars {
        use alloc::string::String;

        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::domain_seq_schemars;

        #[test]
        fn builds_array_with_optional_max_unique_and_items() {
            struct TransparentTagged;
            let mut int_item = Map::new();
            int_item.insert(String::from("type"), Value::from("integer"));
            let bounded = Value::from(domain_seq_schemars::<u16>(
                1,
                Some(5),
                true,
                JsonSchemaVal::from(int_item.clone()),
            ));
            let obj = bounded.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("array")));
            assert_eq!(obj.get("minItems"), Some(&Value::from(1)));
            assert_eq!(obj.get("maxItems"), Some(&Value::from(5)));
            assert_eq!(obj.get("uniqueItems"), Some(&Value::from(true)));
            assert_eq!(obj.get("items"), Some(&Value::Object(int_item.clone())));

            let mut str_item = Map::new();
            str_item.insert(String::from("type"), Value::from("string"));
            assert_eq!(
                Value::from(domain_seq_schemars::<String>(
                    0,
                    None,
                    true,
                    JsonSchemaVal::from(str_item)
                ))
                .get("uniqueItems"),
                Some(&Value::from(true))
            );

            let mut bool_item = Map::new();
            bool_item.insert(String::from("type"), Value::from("boolean"));
            assert_eq!(
                Value::from(domain_seq_schemars::<bool>(
                    0,
                    None,
                    true,
                    JsonSchemaVal::from(bool_item)
                ))
                .get("uniqueItems"),
                Some(&Value::from(true))
            );

            // Non-injective user structs / nullable / float items must omit `uniqueItems`
            // even when their JSON schema looks scalar.
            assert_eq!(
                Value::from(domain_seq_schemars::<TransparentTagged>(
                    0,
                    None,
                    true,
                    JsonSchemaVal::from(int_item)
                ))
                .get("uniqueItems"),
                None
            );
            assert_eq!(
                Value::from(domain_seq_schemars::<Option<Option<u8>>>(
                    0,
                    None,
                    true,
                    JsonSchemaVal::from(true)
                ))
                .get("uniqueItems"),
                None
            );
            assert_eq!(
                Value::from(domain_seq_schemars::<f64>(
                    1,
                    Some(5),
                    true,
                    JsonSchemaVal::from(true)
                ))
                .get("uniqueItems"),
                None
            );

            let unbounded =
                Value::from(domain_seq_schemars::<u8>(0, None, false, JsonSchemaVal::from(false)));
            let obj2 = unbounded.as_object().unwrap();
            assert_eq!(obj2.get("minItems"), Some(&Value::from(0)));
            assert_eq!(obj2.get("maxItems"), None);
            assert_eq!(obj2.get("uniqueItems"), None);
            assert_eq!(obj2.get("items"), Some(&Value::from(false)));
        }
    }

    mod model_seq_schemars {
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_seq_schemars;

        #[test]
        fn builds_bounded_array_with_items() {
            let val = Value::from(model_seq_schemars(1, 5, JsonSchemaVal::from(true)));
            let obj = val.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("array")));
            assert_eq!(obj.get("minItems"), Some(&Value::from(1)));
            assert_eq!(obj.get("maxItems"), Some(&Value::from(5)));
            assert_eq!(obj.get("items"), Some(&Value::from(true)));
        }
    }

    mod float_domain_schemars {
        use serde_json::Value;

        use super::super::float_domain_schemars;
        use crate::algebra::Schema;

        #[test]
        fn rounds_before_projecting_and_keeps_exact_lower_limit() {
            let raw = Schema::FloatInterval { min: 0.7, max: 0.8 };
            let rounded =
                Schema::Float32Interval { min: 0.7_f32.next_up(), max: 0.8_f32.next_down() };
            assert_eq!(float_domain_schemars::<f32>(&raw), crate::schema_to_schemars(&rounded));
            let point = Schema::Float32Interval { min: 0.7, max: 0.7 };
            let json = Value::from(crate::schema_to_schemars(&point));
            assert_eq!(json["minimum"].as_f64(), Some(f64::from(0.7_f32)));
            assert_eq!(json["maximum"].as_f64(), Some(0.7));
        }

        #[test]
        fn widens_f32_endpoints_to_include_ryu_wire_values_and_delegates_f64_and_non_float() {
            // Ratio 0.1..=1.0 on f32: minimum must admit JSON 0.1 (serialized 0.1_f32).
            let ratio_schema = Schema::FloatInterval { min: f64::from(0.1_f32), max: 1.0 };
            let ratio_val = Value::from(float_domain_schemars::<f32>(&ratio_schema));
            let ratio_obj = ratio_val.as_object().unwrap();
            assert_eq!(ratio_obj.get("type"), Some(&Value::from("number")));
            assert_eq!(ratio_obj.get("minimum").and_then(Value::as_f64), Some(0.1_f64));
            assert_eq!(ratio_obj.get("maximum").and_then(Value::as_f64), Some(1.0_f64));

            // Finite f32: bounds must admit serialized f32::MIN (-3.4028235e38) and f32::MAX (3.4028235e38).
            let finite_schema =
                Schema::FloatInterval { min: f64::from(f32::MIN), max: f64::from(f32::MAX) };
            let finite_val = Value::from(float_domain_schemars::<f32>(&finite_schema));
            let finite_obj = finite_val.as_object().unwrap();
            assert!(finite_obj.get("minimum").and_then(Value::as_f64).unwrap() <= -3.402_823_5e38);
            assert!(finite_obj.get("maximum").and_then(Value::as_f64).unwrap() >= 3.402_823_5e38);

            // Non-FloatInterval fallback on f32 and FloatInterval passthrough on f64.
            assert_eq!(
                Value::from(float_domain_schemars::<f32>(&Schema::Opaque)),
                Value::from(true)
            );
            let f64_val = Value::from(float_domain_schemars::<f64>(&ratio_schema));
            assert_eq!(
                f64_val.as_object().unwrap().get("minimum").and_then(Value::as_f64),
                Some(f64::from(0.1_f32))
            );
        }
    }

    mod model_map_schemars {
        use alloc::string::String;

        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::{duration_domain_schemars, model_map_schemars, schema_to_schemars};
        use crate::algebra::{CharSet, Schema};

        #[test]
        fn keeps_the_constraints_beside_a_reference_to_true() {
            let defs = serde_json::json!({
                "Any": true,
                "Empty": {},
                "ToAny": {"$ref": "#/$defs/Any", "minLength": 1},
            });
            let names = |key: Value| {
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::try_from(key).unwrap(),
                    defs.as_object().unwrap(),
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames")
                .cloned()
            };
            let text = serde_json::json!({"type": "string", "maxLength": 1});
            let both = serde_json::json!({"type": "string", "minLength": 1, "maxLength": 1});

            for (target, expected) in [("Any", &text), ("Empty", &text), ("ToAny", &both)] {
                let mut key = text.clone();
                key["$ref"] = Value::from(alloc::format!("#/$defs/{target}"));
                assert_eq!(names(key).as_ref(), Some(expected));
            }
            assert_eq!(names(serde_json::json!({"$ref": "#/$defs/Any"})), None);
            assert_eq!(names(Value::Bool(true)), None);
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn rebases_percent_encoded_urn_and_relative_definition_refs() {
            use super::super::rebase_definition_ref;

            let https = "https://example.org/dir/key";
            let https_new = "https://example.org/dir/key?verin_res=0";
            for (target, expected) in [
                (
                    "https://example.org/dir/key#/%24defs/Letters",
                    Some("https://example.org/dir/key?verin_res=0#/%24defs/Letters"),
                ),
                (
                    "key#/$defs/Letters",
                    Some("https://example.org/dir/key?verin_res=0#/$defs/Letters"),
                ),
                (
                    "./key#/$defs/Letters",
                    Some("https://example.org/dir/key?verin_res=0#/$defs/Letters"),
                ),
                (
                    "../dir/key#/$defs/Letters",
                    Some("https://example.org/dir/key?verin_res=0#/$defs/Letters"),
                ),
                (
                    "/dir/key#/$defs/Letters",
                    Some("https://example.org/dir/key?verin_res=0#/$defs/Letters"),
                ),
                (
                    "//example.org/dir/key#/$defs/Letters",
                    Some("https://example.org/dir/key?verin_res=0#/$defs/Letters"),
                ),
                ("#/$defs/Letters", None),
                ("other#/$defs/Letters", None),
                ("https://example.org/dir/key", None),
                ("https://example.org/dir/key#/$defs", None),
                ("https://example.org/dir/key#/other/Letters", None),
                ("https://other.org/dir/key#/$defs/Letters", None),
                ("1bad:scheme#/$defs/Letters", None),
            ] {
                assert_eq!(
                    rebase_definition_ref(target, https, https_new).as_deref(),
                    expected,
                    "{target}"
                );
            }

            // Query-bearing base, root authority without path, trailing slash, and URN base.
            assert_eq!(
                rebase_definition_ref(
                    "?v=1#/$defs/Letters",
                    "https://example.org/key?v=1",
                    "https://example.org/key?v=1&verin_res=0"
                )
                .as_deref(),
                Some("https://example.org/key?v=1&verin_res=0#/$defs/Letters")
            );
            assert_eq!(
                rebase_definition_ref(
                    "key?v=1#/$defs/Letters",
                    "https://example.org/key?v=1",
                    "https://example.org/key?v=1&verin_res=0"
                )
                .as_deref(),
                Some("https://example.org/key?v=1&verin_res=0#/$defs/Letters")
            );
            assert_eq!(
                rebase_definition_ref(
                    "dir/#/$defs/Letters",
                    "https://example.org/dir/",
                    "https://example.org/dir/?verin_res=0"
                )
                .as_deref(),
                None
            );
            assert_eq!(
                rebase_definition_ref(
                    "/dir/#/$defs/Letters",
                    "https://example.org/dir/",
                    "https://example.org/dir/?verin_res=0"
                )
                .as_deref(),
                Some("https://example.org/dir/?verin_res=0#/$defs/Letters")
            );
            assert_eq!(
                rebase_definition_ref(
                    "key#/$defs/Letters",
                    "https://example.org",
                    "https://example.org?verin_res=0"
                ),
                None
            );
            assert_eq!(
                rebase_definition_ref(
                    "urn:example:key#/$defs/Letters",
                    "urn:example:key",
                    "urn:example:key?verin_res=0"
                )
                .as_deref(),
                Some("urn:example:key?verin_res=0#/$defs/Letters")
            );
            assert_eq!(
                rebase_definition_ref(
                    "rel#/$defs/Letters",
                    "urn:example:key",
                    "urn:example:key?verin_res=0"
                ),
                None
            );
            assert_eq!(
                rebase_definition_ref("urn+v1-a.b:other#/$defs/Letters", https, https_new),
                None
            );
            assert_eq!(rebase_definition_ref("+bad:x#/$defs/Letters", https, https_new), None);
            assert_eq!(
                rebase_definition_ref("http!://other#/$defs/Letters", https, https_new),
                None
            );
            assert_eq!(
                rebase_definition_ref("https://example.org/dir/key#/$defs", https, https_new),
                None
            );
            assert_eq!(
                rebase_definition_ref(
                    "https://example.org/dir/key#/properties/x",
                    https,
                    https_new
                ),
                None
            );
            assert_eq!(
                rebase_definition_ref(
                    "/#/$defs/Letters",
                    "https://example.org/",
                    "https://example.org/?verin_res=0"
                )
                .as_deref(),
                Some("https://example.org/?verin_res=0#/$defs/Letters")
            );
            assert_eq!(
                rebase_definition_ref(
                    "https://example.org/dir/key#not_a_pointer",
                    https,
                    https_new
                ),
                None
            );
            assert_eq!(
                rebase_definition_ref(
                    "https://example.org/dir/key#/definitions/Letters",
                    https,
                    https_new
                )
                .as_deref(),
                Some("https://example.org/dir/key?verin_res=0#/definitions/Letters")
            );
        }

        #[test]
        fn string_union_names_preserves_one_of_and_self_contained_siblings() {
            let project = |key: Value| {
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::try_from(key).unwrap(),
                    &Map::new(),
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames")
                .cloned()
            };

            let one_of = serde_json::json!({
                "title": "Exclusive",
                "oneOf": [
                    {"type": "string", "enum": ["A", "C"]},
                    {"type": "string", "enum": ["B", "C"]},
                ]
            });
            let projected = project(one_of).unwrap();
            assert!(projected.get("oneOf").is_some());
            assert!(projected.get("anyOf").is_none());
            assert!(projected.get("title").is_none());

            let with_sibling = serde_json::json!({
                "anyOf": [
                    {"type": "string", "enum": ["A", "B", "C"]},
                    {"type": "object"}
                ],
                "not": {"const": "C"}
            });
            let projected_sib = project(with_sibling).unwrap();
            assert_eq!(projected_sib["not"], serde_json::json!({"const": "C"}));

            // Non-self-contained sibling falls back conservatively instead of dropping `not`.
            let ref_sibling = serde_json::json!({
                "anyOf": [{"type": "string", "enum": ["A", "B"]}],
                "not": {"$ref": "#/$defs/Forbidden"}
            });
            assert_eq!(project(ref_sibling), None);

            let ref_branch = serde_json::json!({
                "anyOf": [
                    {"type": "string", "$ref": "#/$defs/Other"},
                    {"type": "null"}
                ]
            });
            assert_eq!(project(ref_branch), None);
            assert_eq!(project(serde_json::json!({"oneOf": "bad"})), None);
        }

        #[test]
        fn parse_json_decimal_handles_exact_and_fractional_values() {
            use super::super::{JsonDecimal, parse_decimal_str, parse_json_decimal};

            assert_eq!(parse_json_decimal(&serde_json::json!(-5)), JsonDecimal::Int(-5));
            assert_eq!(
                parse_json_decimal(&serde_json::json!(u64::MAX)),
                JsonDecimal::Int(i128::from(u64::MAX))
            );
            assert_eq!(parse_json_decimal(&serde_json::json!(2.0)), JsonDecimal::Int(2));
            assert_eq!(parse_json_decimal(&serde_json::json!(0.0)), JsonDecimal::Int(0));
            assert_eq!(parse_json_decimal(&serde_json::json!(-0.0)), JsonDecimal::Int(0));
            assert_eq!(
                parse_json_decimal(&serde_json::json!(2.5)),
                JsonDecimal::Between { floor: 2, ceil: 3 }
            );
            assert_eq!(
                parse_json_decimal(&serde_json::json!(-2.5)),
                JsonDecimal::Between { floor: -3, ceil: -2 }
            );
            assert_eq!(
                parse_json_decimal(&serde_json::json!(0.5)),
                JsonDecimal::Between { floor: 0, ceil: 1 }
            );
            assert_eq!(
                parse_json_decimal(&serde_json::json!(-0.5)),
                JsonDecimal::Between { floor: -1, ceil: 0 }
            );
            assert_eq!(
                parse_json_decimal(&serde_json::json!(1e20)),
                JsonDecimal::Int(100_000_000_000_000_000_000)
            );
            assert_eq!(parse_json_decimal(&serde_json::json!(1e50)), JsonDecimal::OutOfRange);
            assert_eq!(parse_json_decimal(&serde_json::json!("2")), JsonDecimal::NotNumber);

            assert_eq!(
                parse_decimal_str("-170141183460469231731687303715884105728"),
                JsonDecimal::Int(i128::MIN)
            );
            assert_eq!(
                parse_decimal_str("-170141183460469231731687303715884105729"),
                JsonDecimal::OutOfRange
            );
            assert_eq!(
                parse_decimal_str("170141183460469231731687303715884105728"),
                JsonDecimal::OutOfRange
            );
            assert_eq!(
                parse_decimal_str("9999999999999999999999999999999999999999"),
                JsonDecimal::OutOfRange
            );
            assert_eq!(
                parse_decimal_str("340282366920938463463374607431768211456"),
                JsonDecimal::OutOfRange
            );
            let mut extreme = super::super::IntKeySpec::default();
            assert_eq!(
                super::super::apply_int_lower_decimal(
                    &mut extreme,
                    &JsonDecimal::Int(i128::MAX),
                    true,
                ),
                None
            );
            assert_eq!(
                super::super::apply_int_upper_decimal(
                    &mut extreme,
                    &JsonDecimal::Int(i128::MIN),
                    true,
                ),
                None
            );
            assert_eq!(
                parse_decimal_str("9999999999999999999999999999999999999999.5"),
                JsonDecimal::OutOfRange
            );
            assert_eq!(
                parse_decimal_str("170141183460469231731687303715884105728.5"),
                JsonDecimal::OutOfRange
            );
            assert_eq!(
                parse_decimal_str("170141183460469231731687303715884105727.5"),
                JsonDecimal::OutOfRange
            );
            assert_eq!(
                parse_decimal_str("-170141183460469231731687303715884105728.5"),
                JsonDecimal::OutOfRange
            );
        }

        #[test]
        fn exact_single_sided_integer_property_names() {
            let empty_defs = Map::new();
            let project = |key: Value| {
                Value::from(model_map_schemars(
                    0,
                    3,
                    &JsonSchemaVal::try_from(key).unwrap(),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames")
                .cloned()
            };

            // Single-sided integer bounds produce exact regexes.
            for (schema, expected_pattern) in [
                (serde_json::json!({"type": "integer", "minimum": 2}), "^(?:[2-9]|[1-9][0-9]+)$"),
                (serde_json::json!({"type": "integer", "minimum": 9}), "^(?:9|[1-9][0-9]+)$"),
                (
                    serde_json::json!({"type": "integer", "minimum": 19}),
                    "^(?:[2-9][0-9]|19|[1-9][0-9]{2,})$",
                ),
                (serde_json::json!({"type": "integer", "minimum": 99}), "^(?:99|[1-9][0-9]{2,})$"),
                (
                    serde_json::json!({"type": "integer", "minimum": 100}),
                    "^(?:[2-9][0-9]{2}|1[1-9][0-9]|10[0-9]|[1-9][0-9]{3,})$",
                ),
                (
                    serde_json::json!({"type": "integer", "minimum": -5}),
                    "^(?:-(?:[1-5])|0|[1-9][0-9]*)$",
                ),
                (serde_json::json!({"type": "integer", "maximum": 3}), "^(?:-[1-9][0-9]*|[0-3])$"),
                (serde_json::json!({"type": "integer", "maximum": -5}), "^-(?:[5-9]|[1-9][0-9]+)$"),
                (serde_json::json!({"type": "integer", "exclusiveMinimum": 0.0}), "^[1-9][0-9]*$"),
                (
                    serde_json::json!({"type": "integer", "exclusiveMinimum": 1.5}),
                    "^(?:[2-9]|[1-9][0-9]+)$",
                ),
                (
                    serde_json::json!({"type": "integer", "exclusiveMaximum": 3.0}),
                    "^(?:-[1-9][0-9]*|[0-2])$",
                ),
                (
                    serde_json::json!({"type": "integer", "maximum": 3.5}),
                    "^(?:-[1-9][0-9]*|[0-3])$",
                ),
            ] {
                let pn = project(schema.clone()).unwrap();
                assert_eq!(pn["pattern"], expected_pattern, "mismatch for {schema}");
            }
            // Boundary `10^38..=i128::MAX` exercises checked_mul(10) saturation in int_range_regex.
            let huge = super::super::int_range_regex(
                100_000_000_000_000_000_000_000_000_000_000_000_000_i128,
                i128::MAX,
            );
            assert!(huge.starts_with("^(?:1[0-6][0-9]{37}|"));
            assert!(huge.ends_with(")$"));
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn exact_or_drop_integer_boolean_and_ref_property_names() {
            let empty_defs = Map::new();
            let project = |key: Value, defs: &Map<String, Value>| {
                Value::from(model_map_schemars(
                    0,
                    3,
                    &JsonSchemaVal::try_from(key).unwrap(),
                    defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames")
                .cloned()
            };

            // Integer `const`, `enum`, and `not` combinations translate exactly or drop.
            assert_eq!(
                project(serde_json::json!({"type": "integer", "const": 4}), &empty_defs),
                Some(serde_json::json!({"type": "string", "enum": ["4"]}))
            );
            assert_eq!(
                project(serde_json::json!({"type": "integer", "const": "a"}), &empty_defs),
                Some(Value::Bool(false))
            );
            assert_eq!(
                project(serde_json::json!({"type": "integer", "const": 1e50}), &empty_defs),
                None
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "enum": [1, 1, 2.5, "x", 3.0], "minimum": 2}),
                    &empty_defs
                ),
                Some(serde_json::json!({"type": "string", "enum": ["3"]}))
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "enum": [1, 3], "maximum": 2}),
                    &empty_defs
                ),
                Some(serde_json::json!({"type": "string", "enum": ["1"]}))
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "enum": [1, 3], "const": 4}),
                    &empty_defs
                ),
                Some(Value::Bool(false))
            );
            assert_eq!(
                project(serde_json::json!({"type": "integer", "enum": [1, 1e50]}), &empty_defs),
                None
            );
            assert_eq!(
                project(serde_json::json!({"type": "integer", "enum": "bad"}), &empty_defs),
                None
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "not": false, "format": "int32"}),
                    &empty_defs
                ),
                Some(serde_json::json!({"type": "string", "pattern": "^(0|-?[1-9][0-9]*)$"}))
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "not": {"const": "abc"}}),
                    &empty_defs
                ),
                Some(serde_json::json!({"type": "string", "pattern": "^(0|-?[1-9][0-9]*)$"}))
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "not": {"const": 1e50}}),
                    &empty_defs
                ),
                None
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "not": {"enum": [1, 1, 1e50]}}),
                    &empty_defs
                ),
                None
            );
            assert_eq!(
                project(serde_json::json!({"type": "integer", "not": 123}), &empty_defs),
                None
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "minimum": 2, "multipleOf": 2}),
                    &empty_defs
                ),
                None
            );
            assert_eq!(
                project(serde_json::json!({"type": "integer", "minimum": "bad"}), &empty_defs),
                None
            );
            assert_eq!(
                project(serde_json::json!({"type": "integer", "maximum": "bad"}), &empty_defs),
                None
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "exclusiveMinimum": 1e50}),
                    &empty_defs
                ),
                None
            );
            assert_eq!(
                project(
                    serde_json::json!({"type": "integer", "exclusiveMaximum": -1e50}),
                    &empty_defs
                ),
                None
            );
            // Boolean key with extra validation keyword drops `propertyNames` (direct and via `$ref`).
            assert_eq!(
                project(serde_json::json!({"type": "boolean", "const": true}), &empty_defs),
                None
            );
            let mut defs = Map::new();
            defs.insert(String::from("BoolDef"), serde_json::json!({"type": "boolean"}));
            assert_eq!(
                project(serde_json::json!({"$ref": "#/$defs/BoolDef", "title": "Flag"}), &defs),
                Some(serde_json::json!({"type": "string", "enum": ["true", "false"]}))
            );
            assert_eq!(
                project(serde_json::json!({"$ref": "#/$defs/BoolDef", "const": true}), &defs),
                None
            );
            defs.insert(
                String::from("StrUnion"),
                serde_json::json!({"anyOf": [{"type": "string", "minLength": 1}, {"type": "null"}]}),
            );
            defs.insert(
                String::from("IntWithNotDup"),
                serde_json::json!({"type": "integer", "not": {"const": 2}}),
            );
            // Untyped `$ref` with validation sibling drops `propertyNames`; annotation-only keeps it.
            assert_eq!(
                project(serde_json::json!({"$ref": "#/$defs/StrUnion", "maxLength": 2}), &defs),
                None
            );
            assert!(
                project(
                    serde_json::json!({"$ref": "#/$defs/StrUnion", "title": "MetaOnly"}),
                    &defs
                )
                .is_some()
            );
            // Duplicate `not` across `$ref` deduplicates cleanly.
            assert_eq!(
                project(
                    serde_json::json!({"$ref": "#/$defs/IntWithNotDup", "not": {"const": 2}}),
                    &defs
                ),
                Some(serde_json::json!({
                    "type": "string",
                    "not": {"const": "2"},
                    "pattern": "^(0|-?[1-9][0-9]*)$"
                }))
            );
            // Integer `$ref` sibling with `exclusiveMinimum` / `exclusiveMaximum` / unsupported keyword.
            defs.insert(String::from("PlainInt"), serde_json::json!({"type": "integer"}));
            assert_eq!(
                project(serde_json::json!({"$ref": "#/$defs/PlainInt", "multipleOf": 2}), &defs),
                None
            );
            // String `$ref` with float-written `minLength`/`maxLength` merges accurately.
            defs.insert(
                String::from("StrBase"),
                serde_json::json!({"type": "string", "minLength": 1.0, "maxLength": 5.0}),
            );
            let str_f = project(
                serde_json::json!({"$ref": "#/$defs/StrBase", "minLength": 2.0, "maxLength": 4.0}),
                &defs,
            )
            .unwrap();
            assert_eq!(str_f["minLength"], 2);
            assert_eq!(str_f["maxLength"], 4);
            // `json_u64_len` rejects non-integer / negative values gracefully.
            assert_eq!(super::super::json_u64_len(&serde_json::json!(-1)), None);
            assert_eq!(super::super::json_u64_len(&serde_json::json!(1.5)), None);
        }

        /// Returns the scoped constraint copy placed under `propertyNames.allOf[0]`.
        fn copied_constraints(key: Value) -> Value {
            let map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::try_from(key).unwrap(),
                &Map::new(),
                JsonSchemaVal::from(true),
            ));
            map["propertyNames"]["allOf"][0].clone()
        }

        #[test]
        fn data_that_looks_like_a_definition_ref_stays() {
            let data = serde_json::json!({"$ref": "https://example.org/key#/$defs/Letters"});

            let copy = copied_constraints(serde_json::json!({
                "$id": "https://example.org/key",
                "type": "string",
                "$defs": {"Letters": {"enum": ["A", "B"]}, "Data": {"const": data}},
                "examples": [data],
            }));

            assert_eq!(copy["$id"], "https://example.org/key?verin_res=0");
            assert_eq!(copy["examples"][0], data);
            assert_eq!(copy["$defs"]["Data"]["const"], data);
        }

        #[test]
        fn refs_inside_unknown_keywords_stay() {
            let data = serde_json::json!({"$ref": "https://example.org/key#/$defs/Letters"});

            let copy = copied_constraints(serde_json::json!({
                "$id": "https://example.org/key",
                "type": "string",
                "$defs": {"Letters": {"enum": ["A", "B"]}},
                "x-example": data,
                "x-list": [data],
                "not": {"x-example": data},
            }));

            assert_eq!(copy["$id"], "https://example.org/key?verin_res=0");
            assert_eq!(copy["x-example"], data);
            assert_eq!(copy["x-list"][0], data);
            assert_eq!(copy["not"]["x-example"], data);
        }

        #[test]
        fn refs_below_subschema_keywords_follow_the_new_identifier() {
            let letters = |id: &str| {
                let target = alloc::format!("{id}#/$defs/Letters");
                serde_json::json!({"$ref": target})
            };
            let old = letters("https://example.org/key");

            let copy = copied_constraints(serde_json::json!({
                "$id": "https://example.org/key",
                "type": "string",
                "$defs": {
                    "Letters": {"enum": ["A", "B"]},
                    "Fields": {
                        "items": [old],
                        "dependencies": {"const": old, "b": ["const"]},
                        "if": {"items": old},
                    },
                },
                "not": {"anyOf": [old]},
            }));

            let (fields, moved) =
                (&copy["$defs"]["Fields"], letters("https://example.org/key?verin_res=0"));
            assert_eq!(copy["not"]["anyOf"][0], moved);
            assert_eq!(fields["items"][0], moved);
            assert_eq!(fields["dependencies"]["const"], moved);
            assert_eq!(fields["dependencies"]["b"], serde_json::json!(["const"]));
            assert_eq!(fields["if"]["items"], moved);
        }

        #[test]
        fn refs_in_schemas_named_like_keywords_follow_the_new_identifier() {
            let letters = |id: &str| {
                let target = alloc::format!("{id}#/$defs/Letters");
                serde_json::json!({"$ref": target})
            };
            let old = letters("https://example.org/key");

            let copy = copied_constraints(serde_json::json!({
                "$id": "https://example.org/key",
                "type": "string",
                "$defs": {
                    "Letters": {"enum": ["A", "B"]},
                    "default": old,
                    "Fields": {
                        "properties": {"enum": old},
                        "patternProperties": {"const": old},
                        "dependentSchemas": {"examples": old},
                    },
                },
                "definitions": {"enum": old},
                "allOf": [{"$ref": "#/$defs/default"}],
            }));

            let (defs, moved) = (&copy["$defs"], letters("https://example.org/key?verin_res=0"));
            assert_eq!(defs["default"], moved);
            assert_eq!(copy["definitions"]["enum"], moved);
            assert_eq!(defs["Fields"]["properties"]["enum"], moved);
            assert_eq!(defs["Fields"]["patternProperties"]["const"], moved);
            assert_eq!(defs["Fields"]["dependentSchemas"]["examples"], moved);
        }

        #[test]
        fn definition_refs_follow_the_new_identifier() {
            // Key schema using identifier `id` and reference prefix `x`.
            let key = |id: &str, x: &str| {
                serde_json::json!({
                    "$defs": {
                        "Text": {"minLength": 1},
                        "Nested": {
                            "$id": "https://example.test/nested",
                            "allOf": [{"$ref": alloc::format!("{x}#/$defs/Text")}],
                        },
                    },
                    "definitions": {"Old": {"maxLength": 3}},
                    "$id": id,
                    "type": "string",
                    "allOf": [
                        {"$ref": alloc::format!("{x}#/$defs/Nested")},
                        {"$ref": alloc::format!("{x}#/definitions/Old")},
                        {"$ref": "#/$defs/Text"},
                        {"$ref": alloc::format!("{id}2#/$defs/Text")},
                        {"$ref": alloc::format!("{id}#/not")},
                    ],
                })
            };
            let (id, relative) = ("https://example.test/key", "key");
            let moved_id = "https://example.test/key?verin_res=0";
            let expected = |id: &str, x: &str| {
                let mut scope = key(id, x);
                scope["$id"] = Value::from(alloc::format!("{id}?verin_res=0"));
                scope.as_object_mut().unwrap().remove("type");
                scope
            };

            for (id, moved) in [(id, moved_id), (relative, relative)] {
                assert_eq!(copied_constraints(key(id, id)), expected(id, moved));
            }
        }

        #[cfg(feature = "regex")]
        #[test]
        fn signed_key_pattern_accepts_only_canonical_zero() {
            // Span 66 (> 64) triggers pattern emission rather than key enumeration.
            let keys = schema_to_schemars(&Schema::IntInterval { min: -65, max: 0 });
            let map = Value::from(model_map_schemars(
                1,
                1,
                &keys,
                &Map::new(),
                JsonSchemaVal::from(true),
            ));
            let re = regex::Regex::new(map["propertyNames"]["pattern"].as_str().unwrap()).unwrap();
            assert!(re.is_match("0"));
            assert!(!re.is_match("-0"));
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn narrows_base_map_schema_with_property_count_bounds_and_property_names() {
            let empty_defs = Map::new();
            // Unconstrained boolean key schema emits no `propertyNames`.
            let val = Value::from(model_map_schemars(
                0,
                8,
                &JsonSchemaVal::from(true),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            let bounds = val.as_object().unwrap();
            assert_eq!(bounds.get("type"), Some(&Value::from("object")));
            assert_eq!(bounds.get("minProperties"), Some(&Value::from(0)));
            assert_eq!(bounds.get("maxProperties"), Some(&Value::from(8)));
            assert_eq!(bounds.get("additionalProperties"), Some(&Value::from(true)));
            assert_eq!(bounds.get("propertyNames"), None);

            // Empty key schema -> `"propertyNames": false`.
            let empty_val = Value::from(model_map_schemars(
                0,
                4,
                &JsonSchemaVal::from(false),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(empty_val["propertyNames"], Value::Bool(false));

            // Constrained string key (direct and via `$ref`) retains minLength, maxLength, pattern.
            let str_key = schema_to_schemars(&Schema::Str {
                min_chars: 2,
                max_chars: Some(2),
                min_bytes: 2,
                max_bytes: Some(2),
                charset: CharSet::ASCII_LOWERCASE,
                opaque: false,
            });
            let str_map = Value::from(model_map_schemars(
                1,
                4,
                &str_key,
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(str_map["propertyNames"], Value::from(str_key.clone()));

            let mut defs = Map::new();
            defs.insert(String::from("TwoLetter"), Value::from(str_key.clone()));
            let mut ref_key = Map::new();
            ref_key.insert(String::from("$ref"), Value::from("#/$defs/TwoLetter"));
            let ref_map = Value::from(model_map_schemars(
                1,
                4,
                &JsonSchemaVal::from(ref_key),
                &defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(ref_map["propertyNames"], Value::from(str_key));

            // Recursive / missing `$ref` or non-local `$ref` omits `propertyNames` without recursing.
            let mut missing_ref = Map::new();
            missing_ref.insert(String::from("$ref"), Value::from("#/$defs/RecursiveNode"));
            let missing_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(missing_ref),
                &defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(missing_map.get("propertyNames"), None);

            let mut external_ref = Map::new();
            external_ref.insert(String::from("$ref"), Value::from("https://example.com/key"));
            let ext_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(external_ref),
                &defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(ext_map.get("propertyNames"), None);

            // Boolean key -> enum ["true", "false"].
            let mut bool_key = Map::new();
            bool_key.insert(String::from("type"), Value::from("boolean"));
            let bool_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(bool_key),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                bool_map["propertyNames"]["enum"],
                Value::Array(alloc::vec![Value::from("true"), Value::from("false")])
            );

            // Small integer range (span == 64 -> 65 items) emits exact enum.
            let small_int = schema_to_schemars(&Schema::IntInterval { min: 1, max: 3 });
            let small_map = Value::from(model_map_schemars(
                0,
                3,
                &small_int,
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                small_map["propertyNames"]["enum"],
                Value::Array(alloc::vec![Value::from("1"), Value::from("2"), Value::from("3")])
            );
            let edge_64 = schema_to_schemars(&Schema::IntInterval { min: 0, max: 64 });
            let edge_64_map = Value::from(model_map_schemars(
                0,
                3,
                &edge_64,
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(edge_64_map["propertyNames"]["enum"].as_array().unwrap().len(), 65);

            // Inverted integer bounds -> `"propertyNames": false`.
            let inv_int = schema_to_schemars(&Schema::IntInterval { min: 5, max: 1 });
            let inv_map = Value::from(model_map_schemars(
                0,
                3,
                &inv_int,
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(inv_map["propertyNames"], Value::Bool(false));

            // Bounded integer ranges with span > 64 emit exact decimal-range regexes.
            let u8_key = schema_to_schemars(&Schema::IntInterval { min: 0, max: 255 });
            let u8_map = Value::from(model_map_schemars(
                0,
                3,
                &u8_key,
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                u8_map["propertyNames"]["pattern"],
                Value::from("^(?:[0-9]|[1-9][0-9]|1[0-9]{2}|2[0-4][0-9]|25[0-5])$")
            );
            let neg_only = schema_to_schemars(&Schema::IntInterval { min: -200, max: -1 });
            let neg_map = Value::from(model_map_schemars(
                0,
                3,
                &neg_only,
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                neg_map["propertyNames"]["pattern"],
                Value::from("^-(?:[1-9]|[1-9][0-9]|1[0-9]{2}|200)$")
            );
            let signed = schema_to_schemars(&Schema::IntInterval { min: -100, max: 100 });
            let signed_map = Value::from(model_map_schemars(
                0,
                3,
                &signed,
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                signed_map["propertyNames"]["pattern"],
                Value::from("^(?:-(?:[1-9]|[1-9][0-9]|100)|[0-9]|[1-9][0-9]|100)$")
            );
            // Half-bounded, excluded-integer, and wide i128 integer schemas preserve exact bounds.
            let mut min_pos = Map::new();
            min_pos.insert(String::from("type"), Value::from("integer"));
            min_pos.insert(String::from("minimum"), Value::from(1));
            let min_pos_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(min_pos),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(min_pos_map["propertyNames"]["pattern"], Value::from("^[1-9][0-9]*$"));
            let mut min_only = Map::new();
            min_only.insert(String::from("type"), Value::from("integer"));
            min_only.insert(String::from("minimum"), Value::from(0));
            let min_only_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(min_only),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(min_only_map["propertyNames"]["pattern"], Value::from("^(0|[1-9][0-9]*)$"));
            let mut max_neg = Map::new();
            max_neg.insert(String::from("type"), Value::from("integer"));
            max_neg.insert(String::from("maximum"), Value::from(-1));
            let max_neg_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(max_neg),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(max_neg_map["propertyNames"]["pattern"], Value::from("^-[1-9][0-9]*$"));
            let mut max_zero = Map::new();
            max_zero.insert(String::from("type"), Value::from("integer"));
            max_zero.insert(String::from("maximum"), Value::from(0));
            let max_zero_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(max_zero),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(max_zero_map["propertyNames"]["pattern"], Value::from("^(0|-[1-9][0-9]*)$"));
            let mut not_const = Map::new();
            not_const.insert(String::from("type"), Value::from("integer"));
            not_const.insert(String::from("minimum"), Value::from(-128));
            not_const.insert(String::from("maximum"), Value::from(127));
            let mut not_zero = Map::new();
            not_zero.insert(String::from("const"), Value::from(0));
            not_const.insert(String::from("not"), Value::Object(not_zero));
            let not_const_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(not_const),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(not_const_map["propertyNames"]["not"]["const"], Value::from("0"));
            let mut not_enum = Map::new();
            not_enum.insert(String::from("type"), Value::from("integer"));
            let mut not_list = Map::new();
            not_list.insert(
                String::from("enum"),
                Value::Array(alloc::vec![Value::from(0), Value::from(2)]),
            );
            not_enum.insert(String::from("not"), Value::Object(not_list));
            let not_enum_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(not_enum),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                not_enum_map["propertyNames"]["not"]["enum"],
                Value::Array(alloc::vec![Value::from("0"), Value::from("2")])
            );
            let mut not_empty = Map::new();
            not_empty.insert(String::from("type"), Value::from("integer"));
            let mut not_empty_list = Map::new();
            not_empty_list.insert(String::from("enum"), Value::Array(alloc::vec![]));
            not_empty.insert(String::from("not"), Value::Object(not_empty_list));
            let not_empty_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(not_empty),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(not_empty_map["propertyNames"].get("not"), None);
            let mut not_other = Map::new();
            not_other.insert(String::from("type"), Value::from("integer"));
            not_other.insert(String::from("not"), Value::Object(Map::new()));
            let not_other_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(not_other),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(not_other_map["propertyNames"], Value::Bool(false));
            let mut not_bool = Map::new();
            not_bool.insert(String::from("type"), Value::from("integer"));
            not_bool.insert(String::from("not"), Value::Bool(true));
            let not_bool_map = Value::from(model_map_schemars(
                0,
                3,
                &JsonSchemaVal::from(not_bool),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(not_bool_map["propertyNames"], Value::Bool(false));
            let wide_i128 =
                schema_to_schemars(&Schema::IntInterval { min: i128::MIN, max: i128::MAX });
            let wide_map = Value::from(model_map_schemars(
                0,
                3,
                &wide_i128,
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(wide_map.get("propertyNames"), None);

            // Non-string-keyable types (object, array, null, Duration anyOf) emit `propertyNames: false`.
            for ty in ["object", "array", "null"] {
                let mut k = Map::new();
                k.insert(String::from("type"), Value::from(ty));
                let m = Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(k),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ));
                assert_eq!(m["propertyNames"], Value::Bool(false));
            }
            let dur_map = Value::from(model_map_schemars(
                0,
                2,
                &duration_domain_schemars(),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(dur_map["propertyNames"], Value::Bool(false));

            // `oneOf` object branches (e.g. `Result<u8, u8>`) and recursive active-model refs emit `propertyNames: false`,
            // while legitimate user `true` schemas remain permissible.
            let mut obj_branch = Map::new();
            obj_branch.insert(String::from("type"), Value::from("object"));
            let mut one_of_obj = Map::new();
            one_of_obj.insert(
                String::from("oneOf"),
                Value::Array(alloc::vec![
                    Value::Object(obj_branch.clone()),
                    Value::Object(obj_branch.clone())
                ]),
            );
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(one_of_obj),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"],
                Value::Bool(false)
            );
            let mut defs = Map::new();
            defs.insert(String::from("InProgress"), Value::Bool(false));
            let mut user_annotated = Map::new();
            user_annotated.insert(String::from("type"), Value::from("string"));
            user_annotated.insert(String::from("__verin_active_backfill"), Value::Bool(true));
            defs.insert(String::from("AnnotatedStr"), Value::Object(user_annotated));
            defs.insert(String::from("UserAnyKey"), Value::Bool(true));
            defs.insert(String::from("DoneObj"), Value::Object(obj_branch.clone()));
            let mut any_obj_def = Map::new();
            any_obj_def.insert(
                String::from("anyOf"),
                Value::Array(alloc::vec![Value::Object(obj_branch)]),
            );
            defs.insert(String::from("AnyObjDef"), Value::Object(any_obj_def));
            let mut cycle_def = Map::new();
            cycle_def.insert(String::from("$ref"), Value::from("#/$defs/SelfCycleRef"));
            defs.insert(String::from("SelfCycleRef"), Value::Object(cycle_def.clone()));
            let mut slash_str = Map::new();
            slash_str.insert(String::from("type"), Value::from("string"));
            defs.insert(String::from("K/K~x%a"), Value::Object(slash_str.clone()));
            defs.insert(
                String::from("K~1K~0x%25a"),
                Value::Object({
                    let mut m = Map::new();
                    m.insert(String::from("type"), Value::from("object"));
                    m
                }),
            );
            defs.insert(String::from("K K"), Value::Object(slash_str.clone()));
            defs.insert(
                String::from("K%20K"),
                Value::Object({
                    let mut m = Map::new();
                    m.insert(String::from("type"), Value::from("boolean"));
                    m
                }),
            );
            defs.insert(String::from("Trailing~"), Value::Object(slash_str.clone()));
            defs.insert(String::from("Literal~z"), Value::Object(slash_str.clone()));
            defs.insert(String::from("Pct%ZZ"), Value::Object(slash_str.clone()));
            defs.insert(String::from("Pct%2Z"), Value::Object(slash_str.clone()));
            defs.insert(String::from("Trunc%2"), Value::Object(slash_str));
            let mut root_ref = Map::new();
            root_ref.insert(String::from("$ref"), Value::from("#"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(root_ref),
                    &defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            // A `$ref` pointing to `false` (schemars's temporary cycle placeholder) omits `propertyNames`.
            let mut prog_ref = Map::new();
            prog_ref.insert(String::from("$ref"), Value::from("#/$defs/InProgress"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(prog_ref),
                    &defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            // A consumer schema carrying `__verin_active_backfill` is never mistaken for a sentinel.
            let mut annotated_ref = Map::new();
            annotated_ref.insert(String::from("$ref"), Value::from("#/$defs/AnnotatedStr"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(annotated_ref),
                    &defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"]["type"],
                Value::from("string")
            );
            // Escaped JSON Pointer (`~1`, `~0`) and percent-encoded (`%20`, `%25`) refs resolve flat keys.
            for escaped in [
                "#/$defs/K~1K~0x%25a",
                "#/$defs/K%20K",
                "#/$defs/Trailing~",
                "#/$defs/Literal~z",
                "#/$defs/Pct%ZZ",
                "#/$defs/Pct%2Z",
                "#/$defs/Trunc%2",
            ] {
                let mut ref_obj = Map::new();
                ref_obj.insert(String::from("$ref"), Value::from(escaped));
                assert_eq!(
                    Value::from(model_map_schemars(
                        0,
                        2,
                        &JsonSchemaVal::from(ref_obj),
                        &defs,
                        JsonSchemaVal::from(true),
                    ))["propertyNames"]["type"],
                    Value::from("string"),
                    "failed to resolve escaped ref {escaped}"
                );
            }
            // RFC 6901 nested pointers (`/` and `%2f`/`%2F`) walk segments instead of matching a flat key.
            let mut nested_defs = defs.clone();
            let mut flat_obj = Map::new();
            flat_obj.insert(String::from("type"), Value::from("object"));
            nested_defs.insert(String::from("A/properties/k"), Value::Object(flat_obj));
            let mut k_str = Map::new();
            k_str.insert(String::from("type"), Value::from("string"));
            k_str.insert(String::from("minLength"), Value::from(1));
            k_str.insert(String::from("maxLength"), Value::from(3));
            k_str.insert(String::from("pattern"), Value::from("^[A-Z]+$"));
            let mut props = Map::new();
            props.insert(String::from("k"), Value::Object(k_str.clone()));
            let mut a_def = Map::new();
            a_def.insert(String::from("properties"), Value::Object(props));
            let mut inner_defs = Map::new();
            inner_defs.insert(String::from("a/b"), Value::Object(k_str.clone()));
            a_def.insert(String::from("$defs"), Value::Object(inner_defs));
            a_def.insert(
                String::from("items"),
                Value::Array(alloc::vec![Value::Object(k_str.clone())]),
            );
            a_def.insert(String::from("scalar"), Value::from(42));
            nested_defs.insert(String::from("A"), Value::Object(a_def));
            for ptr in [
                "#/$defs/A/properties/k",
                "#/$defs/A%2fproperties%2fk",
                "#/$defs/A%2Fproperties%2Fk",
                "#/$defs/A/$defs/a~1b",
                "#/$defs/A/items/0",
            ] {
                let mut r = Map::new();
                r.insert(String::from("$ref"), Value::from(ptr));
                assert_eq!(
                    Value::from(model_map_schemars(
                        0,
                        2,
                        &JsonSchemaVal::from(r),
                        &nested_defs,
                        JsonSchemaVal::from(true),
                    ))["propertyNames"]["type"],
                    Value::from("string"),
                    "failed to resolve nested pointer {ptr}"
                );
            }
            for bad_ptr in [
                "#/$defs",
                "#/other/Word",
                "#/$defs/A/properties/missing",
                "#/$defs/A/scalar/x",
                "#/$defs/A/items/bad",
                "#/$defs/A/items/9",
            ] {
                let mut r = Map::new();
                r.insert(String::from("$ref"), Value::from(bad_ptr));
                assert_eq!(
                    Value::from(model_map_schemars(
                        0,
                        2,
                        &JsonSchemaVal::from(r),
                        &nested_defs,
                        JsonSchemaVal::from(true),
                    ))
                    .get("propertyNames"),
                    None
                );
            }
            // Chained `$ref` (`Alias1 -> Alias2 -> Word`) and sibling constraints beside `$ref`.
            let mut chain_defs = nested_defs;
            chain_defs.insert(String::from("Word"), Value::Object(k_str));
            let mut alias2 = Map::new();
            alias2.insert(String::from("$ref"), Value::from("#/$defs/Word"));
            chain_defs.insert(String::from("Alias2"), Value::Object(alias2));
            let mut alias1 = Map::new();
            alias1.insert(String::from("$ref"), Value::from("#/$defs/Alias2"));
            chain_defs.insert(String::from("Alias1"), Value::Object(alias1));
            let mut sib_str = Map::new();
            sib_str.insert(String::from("$ref"), Value::from("#/$defs/Alias1"));
            sib_str.insert(String::from("type"), Value::from("string"));
            sib_str.insert(String::from("maxLength"), Value::from(1));
            sib_str.insert(String::from("minLength"), Value::from(1));
            sib_str.insert(String::from("pattern"), Value::from("^A$"));
            sib_str.insert(String::from("title"), Value::from("IgnoredMeta"));
            let sib_str_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(sib_str),
                &chain_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(sib_str_map["propertyNames"]["maxLength"], Value::from(1));
            assert_eq!(sib_str_map["propertyNames"]["allOf"][0]["pattern"], Value::from("^A$"));
            // Second overlapping sibling constraint appends to an existing `allOf`.
            let mut sib_all_of = Map::new();
            sib_all_of.insert(String::from("$ref"), Value::from("#/$defs/Word"));
            sib_all_of.insert(String::from("pattern"), Value::from("^A"));
            chain_defs.insert(String::from("WithPat"), Value::Object(sib_all_of));
            let mut sib_all_of2 = Map::new();
            sib_all_of2.insert(String::from("$ref"), Value::from("#/$defs/WithPat"));
            sib_all_of2.insert(String::from("pattern"), Value::from("A$"));
            sib_all_of2.insert(String::from("format"), Value::from("custom"));
            let sib_all_of_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(sib_all_of2),
                &chain_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(sib_all_of_map["propertyNames"]["allOf"].as_array().unwrap().len(), 2);
            assert_eq!(sib_all_of_map["propertyNames"]["format"], Value::from("custom"));
            // Sibling integer bounds narrow referenced integer keys.
            let mut small_int = Map::new();
            small_int.insert(String::from("type"), Value::from("integer"));
            small_int.insert(String::from("minimum"), Value::from(1));
            small_int.insert(String::from("maximum"), Value::from(3));
            chain_defs.insert(String::from("SmallInt"), Value::Object(small_int));
            let mut sib_int = Map::new();
            sib_int.insert(String::from("$ref"), Value::from("#/$defs/SmallInt"));
            sib_int.insert(String::from("maximum"), Value::from(1));
            sib_int.insert(String::from("minimum"), Value::from(1));
            let sib_int_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(sib_int),
                &chain_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                sib_int_map["propertyNames"]["enum"],
                Value::Array(alloc::vec![Value::from("1")])
            );
            // Sibling bounds filling missing `type` / missing bounds, and contradictory siblings -> `false`.
            let mut untyped_def = Map::new();
            untyped_def.insert(String::from("description"), Value::from("untyped"));
            chain_defs.insert(String::from("UntypedDef"), Value::Object(untyped_def));
            let mut fill_sib = Map::new();
            fill_sib.insert(String::from("$ref"), Value::from("#/$defs/UntypedDef"));
            fill_sib.insert(String::from("type"), Value::from("integer"));
            fill_sib.insert(String::from("minimum"), Value::from(2));
            fill_sib.insert(String::from("maximum"), Value::from(2));
            let fill_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(fill_sib),
                &chain_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                fill_map["propertyNames"]["enum"],
                Value::Array(alloc::vec![Value::from("2")])
            );
            let mut fill_str_sib = Map::new();
            fill_str_sib.insert(String::from("$ref"), Value::from("#/$defs/UntypedDef"));
            fill_str_sib.insert(String::from("type"), Value::from("string"));
            fill_str_sib.insert(String::from("minLength"), Value::from(2));
            fill_str_sib.insert(String::from("maxLength"), Value::from(1));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(fill_str_sib),
                    &chain_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"],
                Value::Bool(false)
            );
            let mut mismatch_sib = Map::new();
            mismatch_sib.insert(String::from("$ref"), Value::from("#/$defs/Word"));
            mismatch_sib.insert(String::from("type"), Value::from("integer"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(mismatch_sib),
                    &chain_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"],
                Value::Bool(false)
            );
            // Non-string-keyable sibling with `$ref` and local `$id` scope resolution (`$defs`, `definitions`, none).
            let mut scoped_defs_key = Map::new();
            scoped_defs_key.insert(String::from("$id"), Value::from("https://example.test/a"));
            let mut local_d = Map::new();
            let mut local_s = Map::new();
            local_s.insert(String::from("type"), Value::from("string"));
            local_d.insert(String::from("Shared"), Value::Object(local_s.clone()));
            scoped_defs_key.insert(String::from("$defs"), Value::Object(local_d.clone()));
            scoped_defs_key.insert(String::from("$ref"), Value::from("#/$defs/Shared"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(scoped_defs_key),
                    &chain_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"]["type"],
                Value::from("string")
            );
            let mut scoped_draft7_key = Map::new();
            scoped_draft7_key.insert(String::from("$id"), Value::from("https://example.test/b"));
            scoped_draft7_key.insert(String::from("definitions"), Value::Object(local_d));
            scoped_draft7_key.insert(String::from("$ref"), Value::from("#/definitions/Shared"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(scoped_draft7_key),
                    &chain_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"]["type"],
                Value::from("string")
            );
            let mut scoped_orphan = Map::new();
            scoped_orphan.insert(String::from("$id"), Value::from("https://example.test/c"));
            scoped_orphan.insert(String::from("$ref"), Value::from("#/$defs/Word"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(scoped_orphan),
                    &chain_defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            // Cycle across two `$defs` terminates cleanly.
            let mut cyc_a = Map::new();
            cyc_a.insert(String::from("$ref"), Value::from("#/$defs/CycB"));
            let mut cyc_b = Map::new();
            cyc_b.insert(String::from("$ref"), Value::from("#/$defs/CycA"));
            chain_defs.insert(String::from("CycA"), Value::Object(cyc_a.clone()));
            chain_defs.insert(String::from("CycB"), Value::Object(cyc_b));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(cyc_a),
                    &chain_defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            let mut alias_to_false = Map::new();
            alias_to_false.insert(String::from("$ref"), Value::from("#/$defs/InProgress"));
            chain_defs.insert(String::from("AliasToFalse"), Value::Object(alias_to_false));
            // Direct helper coverage for `value_has_false_ref`.
            let chain_scope = Some((&chain_defs, "#/$defs/"));
            let mut v = alloc::vec::Vec::new();
            assert!(!super::super::value_has_false_ref(&Value::Bool(true), chain_scope, &mut v));
            let mut non_ref_obj = Map::new();
            non_ref_obj.insert(String::from("type"), Value::from("string"));
            assert!(!super::super::value_has_false_ref(
                &Value::Object(non_ref_obj),
                chain_scope,
                &mut v,
            ));
            let mut to_cyc = Map::new();
            to_cyc.insert(String::from("$ref"), Value::from("#/$defs/CycA"));
            assert!(
                super::super::value_has_false_ref(&Value::Object(to_cyc), chain_scope, &mut v,)
            );
            let mut to_orphan = Map::new();
            to_orphan.insert(String::from("$id"), Value::from("https://example.test/d"));
            to_orphan.insert(String::from("$ref"), Value::from("#/$defs/InProgress"));
            assert!(!super::super::value_has_false_ref(
                &Value::Object(to_orphan),
                chain_scope,
                &mut v,
            ));
            let mut to_missing = Map::new();
            to_missing.insert(String::from("$ref"), Value::from("#/$defs/NoSuch"));
            assert!(super::super::value_has_false_ref(
                &Value::Object(to_missing),
                chain_scope,
                &mut v,
            ));
            let mut to_external = Map::new();
            to_external.insert(String::from("$ref"), Value::from("https://example.test/ext"));
            assert!(!super::super::value_has_false_ref(
                &Value::Object(to_external),
                chain_scope,
                &mut v,
            ));
            let mut to_false_chain = Map::new();
            to_false_chain.insert(String::from("$ref"), Value::from("#/$defs/AliasToFalse"));
            assert!(super::super::value_has_false_ref(
                &Value::Object(to_false_chain),
                chain_scope,
                &mut v,
            ));
            let mut any_of_false = Map::new();
            any_of_false.insert(
                String::from("anyOf"),
                Value::Array(alloc::vec![
                    serde_json::json!({"type": "array"}),
                    serde_json::json!({"$ref": "#/$defs/AliasToFalse"}),
                ]),
            );
            assert!(super::super::value_has_false_ref(
                &Value::Object(any_of_false),
                Some((&chain_defs, "#/$defs/")),
                &mut v,
            ));
            assert!(super::super::value_has_false_ref(
                &serde_json::json!({"$ref": "#"}),
                Some((&chain_defs, "#/$defs/")),
                &mut v,
            ));

            // S15-3..S15-9: resource-scoped cycles, branch `$id` isolation, orphan
            // `$ref` preservation, conditional `if`/`then`/`else` isolation,
            // non-string `minLength`/`maxLength`, and `integer` / `number` / array type
            // set intersection.
            assert_eq!(super::super::json_type_mask(&Value::from("unknown")), None);
            assert_eq!(super::super::json_type_mask(&Value::from(42)), None);
            assert_eq!(super::super::json_type_mask(&serde_json::json!([123])), None);
            assert_eq!(super::super::json_type_mask(&serde_json::json!(["string", "bogus"])), None);
            assert_eq!(super::super::json_type_mask(&serde_json::json!([])), None);
            assert_eq!(
                super::super::mask_to_json_type(
                    super::super::json_type_mask(&serde_json::json!([
                        "null", "boolean", "object", "array", "number", "string"
                    ]))
                    .unwrap()
                ),
                Some(serde_json::json!(["null", "boolean", "object", "array", "string", "number"]))
            );
            assert_eq!(
                super::super::mask_to_json_type(
                    super::super::json_type_mask(&Value::from("integer")).unwrap()
                        & super::super::json_type_mask(&Value::from("number")).unwrap()
                ),
                Some(Value::from("integer"))
            );
            assert_eq!(super::super::mask_to_json_type(0), None);

            // S15-3 (L107): same `#/$defs/Letter` fragment in two distinct resources.
            let mut two_res_defs = Map::new();
            two_res_defs.insert(
                String::from("Letter"),
                serde_json::json!({
                    "$id": "https://example.test/other.json",
                    "$defs": {
                        "Letter": {"type": "string", "pattern": "^[A-Z]$", "minLength": 1, "maxLength": 1}
                    },
                    "$ref": "#/$defs/Letter"
                }),
            );
            let two_res_key =
                JsonSchemaVal::try_from(serde_json::json!({"$ref": "#/$defs/Letter"})).unwrap();
            let two_res_map = Value::from(model_map_schemars(
                0,
                2,
                &two_res_key,
                &two_res_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(two_res_map["propertyNames"]["pattern"], "^[A-Z]$");

            // S15-4 (L108): local `$ref` in `anyOf`/`allOf` under `$id` does not resolve
            // against outer `$defs`.
            let mut outer_shared_defs = Map::new();
            outer_shared_defs.insert(String::from("Shared"), serde_json::json!({"type": "object"}));
            let local_anyof_key = JsonSchemaVal::try_from(serde_json::json!({
                "$id": "https://example.test/local.json",
                "$defs": {"Shared": {"type": "string"}},
                "anyOf": [{"$ref": "#/$defs/Shared"}]
            }))
            .unwrap();
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &local_anyof_key,
                    &outer_shared_defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            let local_allof_nonkey = JsonSchemaVal::try_from(serde_json::json!({
                "allOf": [{"type": "object"}]
            }))
            .unwrap();
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &local_allof_nonkey,
                    &outer_shared_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"],
                Value::Bool(false)
            );

            // S15-5 (L109): sibling `allOf` with local `$ref` in `$id` resource keeps its
            // owning `$id`+`$defs` in isolated `allOf` members with non-colliding `$id`,
            // while top-level `propertyNames` stays in root scope.
            let orphan_key = JsonSchemaVal::try_from(serde_json::json!({
                "$id": "https://example.test/key.json",
                "$defs": {
                    "Word": {"type": "string", "allOf": [{"$ref": "#/$defs/Text"}]},
                    "Text": {"type": "string", "minLength": 1}
                },
                "allOf": [{"$ref": "#/$defs/Text"}],
                "$ref": "#/$defs/Word"
            }))
            .unwrap();
            let orphan_map = Value::from(model_map_schemars(
                0,
                2,
                &orphan_key,
                &defs,
                JsonSchemaVal::from(true),
            ));
            assert!(orphan_map["propertyNames"].get("$id").is_none());
            assert_eq!(
                orphan_map["propertyNames"]["allOf"][0]["$id"],
                "https://example.test/key.json?verin_res=0"
            );
            assert_eq!(
                orphan_map["propertyNames"]["allOf"][1]["$id"],
                "https://example.test/key.json?verin_res=1"
            );
            let orphan_sib_key = JsonSchemaVal::try_from(serde_json::json!({
                "$id": "https://example.test/sib.json?v=1#frag",
                "$defs": {
                    "Word": {"type": "string"},
                    "Text": {"type": "string", "minLength": 1}
                },
                "allOf": [{"$ref": "#/$defs/Text"}],
                "$ref": "#/$defs/Word"
            }))
            .unwrap();
            let orphan_sib_map = Value::from(model_map_schemars(
                0,
                2,
                &orphan_sib_key,
                &defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(
                orphan_sib_map["propertyNames"]["allOf"][0]["$id"],
                "https://example.test/sib.json?v=1&verin_res=0"
            );
            // Nested `$id` target isolates its own `$id`/`$defs` while sibling non-ref
            // colliding keyword (`pattern`) and nested `not` stay isolated without `$id`.
            let nested_res_key = JsonSchemaVal::try_from(serde_json::json!({
                "$id": "https://example.test/outer.json",
                "$defs": {
                    "Word": {
                        "$id": "https://example.test/inner.json",
                        "$defs": {"Forbidden": {"const": "bad"}},
                        "type": "string",
                        "pattern": "^[a-z]+$",
                        "not": {"$ref": "#/$defs/Forbidden"}
                    }
                },
                "pattern": "^[a-z]{1,4}$",
                "not": {"const": "zz"},
                "$ref": "#/$defs/Word"
            }))
            .unwrap();
            let nested_res_map = Value::from(model_map_schemars(
                0,
                2,
                &nested_res_key,
                &defs,
                JsonSchemaVal::from(true),
            ));
            assert!(nested_res_map["propertyNames"].get("$id").is_none());
            assert_eq!(
                nested_res_map["propertyNames"]["allOf"][0]["$id"],
                "https://example.test/inner.json?verin_res=0"
            );
            assert!(nested_res_map["propertyNames"]["allOf"][1].get("$id").is_none());

            // Delayed `type: "string"` in outer layer preserves intermediate `minLength`/
            // `pattern`, sibling `not` on `integer` is preserved, and `anyOf`+`oneOf` checks both.
            let mut delayed_defs = Map::new();
            delayed_defs.insert(String::from("BaseUntyped"), serde_json::json!({}));
            delayed_defs.insert(
                String::from("MidConstraints"),
                serde_json::json!({
                    "$ref": "#/$defs/BaseUntyped",
                    "minLength": 2,
                    "maxLength": 4,
                    "pattern": "^[a-z]+$"
                }),
            );
            let delayed_key = JsonSchemaVal::try_from(serde_json::json!({
                "$ref": "#/$defs/MidConstraints",
                "type": "string"
            }))
            .unwrap();
            let delayed_map = Value::from(model_map_schemars(
                0,
                2,
                &delayed_key,
                &delayed_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(delayed_map["propertyNames"]["minLength"], 2);
            assert_eq!(delayed_map["propertyNames"]["maxLength"], 4);
            assert_eq!(delayed_map["propertyNames"]["pattern"], "^[a-z]+$");

            let mut int_sib_defs = Map::new();
            int_sib_defs.insert(
                String::from("IntBase"),
                serde_json::json!({"type": "integer", "minimum": -10, "maximum": 10}),
            );
            let int_sib_not = JsonSchemaVal::try_from(serde_json::json!({
                "$ref": "#/$defs/IntBase",
                "not": {"const": 0}
            }))
            .unwrap();
            let int_sib_map = Value::from(model_map_schemars(
                0,
                2,
                &int_sib_not,
                &int_sib_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(int_sib_map["propertyNames"]["not"]["const"], "0");
            int_sib_defs.insert(
                String::from("IntWithNot"),
                serde_json::json!({"type": "integer", "minimum": -10, "maximum": 10, "not": {"const": 1}}),
            );
            let int_both_not = JsonSchemaVal::try_from(serde_json::json!({
                "$ref": "#/$defs/IntWithNot",
                "not": {"const": 2}
            }))
            .unwrap();
            let int_both_map = Value::from(model_map_schemars(
                0,
                2,
                &int_both_not,
                &int_sib_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(int_both_map["propertyNames"]["not"]["enum"], serde_json::json!(["1", "2"]));

            let any_plus_one = JsonSchemaVal::try_from(serde_json::json!({
                "anyOf": [{"type": "string"}],
                "oneOf": [{"type": "object"}]
            }))
            .unwrap();
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &any_plus_one,
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"],
                Value::Bool(false)
            );

            // S15-6 (L110): sibling `if`/`then`/`else` stays isolated in `allOf`.
            let mut cond_defs = Map::new();
            cond_defs.insert(
                String::from("BaseIf"),
                serde_json::json!({"type": "string", "enum": ["A", "B"], "if": {"const": "A"}}),
            );
            let cond_key = JsonSchemaVal::try_from(serde_json::json!({
                "$ref": "#/$defs/BaseIf",
                "then": {"const": "B"}
            }))
            .unwrap();
            let cond_map = Value::from(model_map_schemars(
                0,
                2,
                &cond_key,
                &cond_defs,
                JsonSchemaVal::from(true),
            ));
            assert!(cond_map["propertyNames"].get("then").is_none());
            assert_eq!(cond_map["propertyNames"]["allOf"][0]["then"]["const"], "B");

            // S15-8 (L112) & S15-9 (L113): `minLength`/`maxLength` ignored on integers,
            // and `integer` + `number` overlap stays `integer`.
            let mut num_defs = Map::new();
            num_defs.insert(
                String::from("SmallInt"),
                serde_json::json!({"type": "integer", "minimum": 1, "maximum": 3}),
            );
            let num_key = JsonSchemaVal::try_from(serde_json::json!({
                "$ref": "#/$defs/SmallInt",
                "type": "number",
                "minLength": 2,
                "maxLength": 1
            }))
            .unwrap();
            let num_map = Value::from(model_map_schemars(
                0,
                2,
                &num_key,
                &num_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(num_map["propertyNames"]["enum"], serde_json::json!(["1", "2", "3"]));
            let invalid_ty_key = JsonSchemaVal::try_from(serde_json::json!({
                "$ref": "#/$defs/SmallInt",
                "type": 123
            }))
            .unwrap();
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &invalid_ty_key,
                    &num_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"]["enum"],
                serde_json::json!(["1", "2", "3"])
            );
            // Multi-segment ref and malformed prefix are not top-level def names.
            assert_eq!(super::super::resolved_def_name("#/$defs/A/properties/k", "#/$defs/"), None);
            assert_eq!(super::super::resolved_def_name("#/$defs/Word", "invalid"), None);
            // Invalid UTF-8 percent-escape in `$ref` fails cleanly without matching.
            let mut bad_utf8_ref = Map::new();
            bad_utf8_ref.insert(String::from("$ref"), Value::from("#/$defs/%FF"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(bad_utf8_ref),
                    &defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            // Integer `not` with sibling keywords (e.g. `maximum: 0`) omits `not` to remain a sound superset.
            let mut int_not_sibling = Map::new();
            int_not_sibling.insert(String::from("type"), Value::from("integer"));
            int_not_sibling.insert(String::from("minimum"), Value::from(1));
            int_not_sibling.insert(String::from("maximum"), Value::from(255));
            let mut not_with_max = Map::new();
            not_with_max.insert(
                String::from("enum"),
                Value::Array(alloc::vec![Value::from(0), Value::from(1)]),
            );
            not_with_max.insert(String::from("maximum"), Value::from(0));
            int_not_sibling.insert(String::from("not"), Value::Object(not_with_max));
            let sibling_pn = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(int_not_sibling),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(sibling_pn["propertyNames"].get("not"), None);
            let mut int_not_non_int = Map::new();
            int_not_non_int.insert(String::from("type"), Value::from("integer"));
            int_not_non_int.insert(String::from("minimum"), Value::from(1));
            int_not_non_int.insert(String::from("maximum"), Value::from(255));
            let mut not_str_enum = Map::new();
            not_str_enum.insert(String::from("enum"), Value::Array(alloc::vec![Value::from("x")]));
            int_not_non_int.insert(String::from("not"), Value::Object(not_str_enum));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(int_not_non_int),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"]
                    .get("not"),
                None
            );

            let mut not_min = Map::new();
            not_min.insert(String::from("minimum"), Value::from(5));
            let mut int_not_min = Map::new();
            int_not_min.insert(String::from("type"), Value::from("integer"));
            int_not_min.insert(String::from("not"), Value::Object(not_min));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(int_not_min),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"]
                    .get("not"),
                None
            );

            let mut user_any_ref = Map::new();
            user_any_ref.insert(String::from("$ref"), Value::from("#/$defs/UserAnyKey"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(user_any_ref),
                    &defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            let mut done_ref = Map::new();
            done_ref.insert(String::from("$ref"), Value::from("#/$defs/DoneObj"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(done_ref),
                    &defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"],
                Value::Bool(false)
            );
            let mut any_def_ref = Map::new();
            any_def_ref.insert(String::from("$ref"), Value::from("#/$defs/AnyObjDef"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(any_def_ref),
                    &defs,
                    JsonSchemaVal::from(true),
                ))["propertyNames"],
                Value::Bool(false)
            );
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(cycle_def),
                    &defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );

            // Nested anyOf with non-object branch, empty anyOf, number key, and untyped key omit `propertyNames`.
            let mut nested_any = Map::new();
            nested_any.insert(
                String::from("anyOf"),
                Value::Array(alloc::vec![
                    Value::from(duration_domain_schemars()),
                    Value::Bool(true)
                ]),
            );
            let nested_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(nested_any),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(nested_map.get("propertyNames"), None);

            let mut any_non_obj = Map::new();
            any_non_obj.insert(
                String::from("anyOf"),
                Value::Array(alloc::vec![Value::Object(Map::new())]),
            );
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(any_non_obj),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );

            let mut empty_any = Map::new();
            empty_any.insert(String::from("anyOf"), Value::Array(alloc::vec![]));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(empty_any.clone()),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            let mut nested_empty_any = Map::new();
            nested_empty_any
                .insert(String::from("anyOf"), Value::Array(alloc::vec![Value::Object(empty_any)]));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(nested_empty_any),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );

            let mut num_key = Map::new();
            num_key.insert(String::from("type"), Value::from("number"));
            assert_eq!(
                Value::from(model_map_schemars(
                    0,
                    2,
                    &JsonSchemaVal::from(num_key),
                    &empty_defs,
                    JsonSchemaVal::from(true),
                ))
                .get("propertyNames"),
                None
            );
            let untyped_map = Value::from(model_map_schemars(
                0,
                2,
                &JsonSchemaVal::from(Map::new()),
                &empty_defs,
                JsonSchemaVal::from(true),
            ));
            assert_eq!(untyped_map.get("propertyNames"), None);
        }
    }

    mod http_url_schemars {
        use serde_json::Value;

        use super::super::http_url_schemars;

        #[test]
        fn builds_uri_format_string_schema_with_http_url_bounds() {
            let val = Value::from(http_url_schemars());
            let obj = val.as_object().unwrap();
            assert_eq!(obj.get("type"), Some(&Value::from("string")));
            assert_eq!(obj.get("format"), None);
            assert_eq!(obj.get("pattern"), Some(&Value::from("^https?://")));
            assert_eq!(obj.get("minLength"), Some(&Value::from(1)));
            assert_eq!(obj.get("maxLength"), Some(&Value::from(2048)));
        }
    }

    mod extended_date_field_schemars {
        use serde_json::Value;

        use super::super::extended_date_field_schemars;

        #[test]
        fn builds_disjoint_one_of_rfc3339_and_extended_year_pattern() {
            let val = Value::from(extended_date_field_schemars());
            let one_of = val.as_object().unwrap().get("oneOf").unwrap().as_array().unwrap();
            assert_eq!(one_of.len(), 2);
            assert_eq!(one_of[0].get("format"), Some(&Value::from("date")));
            assert!(
                one_of[0].get("pattern").and_then(Value::as_str).unwrap().starts_with("^[0-9]{4}-")
            );
            assert!(one_of[1].get("pattern").and_then(Value::as_str).unwrap().starts_with('^'));
        }
    }

    mod type_schema_id {
        use super::super::type_schema_id;

        #[test]
        fn distinguishes_integer_widths() {
            let narrow = type_schema_id::<u8>();
            let wide = type_schema_id::<u16>();
            assert_ne!(narrow, wide);
            assert!(narrow.contains("u8#TypeId"));
            assert!(wide.contains("u16#TypeId"));
            assert!(type_schema_id::<Option<u8>>().starts_with("core::option::Option<u8>#TypeId"));
        }

        #[test]
        fn distinguishes_block_local_types_with_identical_type_names() {
            let first = {
                struct Entry;
                type_schema_id::<Entry>()
            };
            let second = {
                struct Entry;
                type_schema_id::<Entry>()
            };
            assert_ne!(first, second);
            assert!(first.contains("Entry#TypeId"));
            assert!(second.contains("Entry#TypeId"));
        }
    }

    mod sanitize_schema_type_name {
        use super::super::{sanitize_schema_name_str, sanitize_schema_type_name};

        #[test]
        fn produces_openapi_component_safe_tokens() {
            assert_eq!(sanitize_schema_name_str(""), "_");
            assert_eq!(sanitize_schema_name_str("()"), "_");
            assert_eq!(sanitize_schema_name_str("u8"), "u8");
            assert_eq!(sanitize_schema_name_str("foo-bar.baz_1"), "foo-bar.baz_1");
            assert_eq!(sanitize_schema_name_str("::leading::"), "leading");
            assert_eq!(sanitize_schema_name_str("alloc::string::String"), "alloc_string_String");
            assert_eq!(
                sanitize_schema_name_str("core::option::Option<u8>"),
                "core_option_Option_u8"
            );
            assert_eq!(
                sanitize_schema_name_str("(u8, alloc::string::String)"),
                "u8_alloc_string_String"
            );

            assert_eq!(sanitize_schema_type_name::<u8>(), "u8");
            assert_eq!(sanitize_schema_type_name::<()>(), "_");
            assert_eq!(sanitize_schema_type_name::<Option<u8>>(), "core_option_Option_u8");
            assert_eq!(sanitize_schema_type_name::<alloc::string::String>(), "alloc_string_String");
            assert_eq!(
                sanitize_schema_type_name::<(u8, alloc::string::String)>(),
                "u8_alloc_string_String"
            );
        }
    }

    mod total_map {
        use schemars::JsonSchema;
        use serde_json::Value;

        use crate::kernel::Value as VerinValue;
        use crate::primitive::{ClosedSet, TotalMap};

        #[test]
        fn disambiguates_block_local_closed_sets_sharing_type_name() {
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            enum Key {
                A,
            }
            impl crate::kernel::ValueSeal for Key {}
            impl VerinValue for Key {}
            impl ClosedSet for Key {
                const COUNT: usize = 1;
                fn index(self) -> usize {
                    0
                }
                fn as_str(self) -> &'static str {
                    ""
                }
                fn members() -> &'static [Self] {
                    &[Self::A]
                }
            }
            type Left = Result<TotalMap<Key, u8>, u8>;
            assert_eq!(Key::A.index(), 0);
            let left_id = TotalMap::<Key, u8>::schema_id();
            assert!(left_id.contains("#TypeId"));
            {
                #[derive(Debug, Clone, Copy, PartialEq, Eq)]
                enum Key {
                    B,
                }
                impl crate::kernel::ValueSeal for Key {}
                impl VerinValue for Key {}
                impl ClosedSet for Key {
                    const COUNT: usize = 1;
                    fn index(self) -> usize {
                        0
                    }
                    fn as_str(self) -> &'static str {
                        "é"
                    }
                    fn members() -> &'static [Self] {
                        &[Self::B]
                    }
                }
                type Right = Result<TotalMap<Key, u8>, u8>;
                assert_eq!(Key::B.index(), 0);
                let right_id = TotalMap::<Key, u8>::schema_id();
                assert_ne!(left_id, right_id);

                let schema = Value::from(schemars::schema_for!((Left, Right)));
                let defs = schema["$defs"].as_object().unwrap();
                assert_eq!(defs.len(), 2);
                let rendered = serde_json::to_string(&schema).unwrap();
                assert!(rendered.contains("\"\""));
                assert!(rendered.contains("\"é\""));
            }
        }
    }

    mod str_normalized {
        use schemars::generate::{Contract, SchemaSettings};
        use serde_json::{Value, json};

        use super::super::{
            SchemarsGenerator, StrSchemaCase, StrSchemaTrim, str_normalized_schemars,
        };
        use crate::algebra::{CharSet, Schema};

        fn ser_generator() -> SchemarsGenerator {
            SchemaSettings::default().with(|s| s.contract = Contract::Serialize).into_generator()
        }

        fn de_generator() -> SchemarsGenerator {
            SchemarsGenerator::default()
        }

        fn str_schema(
            min_chars: usize,
            max_chars: Option<usize>,
            min_bytes: usize,
            max_bytes: Option<usize>,
            charset: CharSet,
        ) -> Schema {
            Schema::Str { min_chars, max_chars, min_bytes, max_bytes, charset, opaque: false }
        }

        #[test]
        fn trim_deserialize_max_length_matches_stacked_and_inverted_bounds() {
            let de = de_generator();
            let unconstrained = str_schema(0, None, 0, None, CharSet::ANY);
            let max_len = |byte_ranges: &[(usize, usize)],
                           char_ranges: &[(usize, usize)],
                           discrete_bytes: &[usize]| {
                Value::from(str_normalized_schemars(
                    &unconstrained,
                    byte_ranges,
                    char_ranges,
                    discrete_bytes,
                    Some(StrSchemaTrim::Unicode),
                    None,
                    &de,
                ))
                .get("maxLength")
                .and_then(Value::as_u64)
            };

            assert_eq!(max_len(&[], &[], &[]), None);
            assert_eq!(max_len(&[(1, 4), (2, 7)], &[], &[]), Some(68));
            assert_eq!(max_len(&[(5, 2)], &[], &[]), Some(64));
            assert_eq!(max_len(&[], &[(1, 3), (0, 5)], &[]), Some(67));
            assert_eq!(max_len(&[], &[(5, 2)], &[]), Some(64));
            assert_eq!(max_len(&[(1, 4)], &[(1, 2)], &[]), Some(68));
            assert_eq!(max_len(&[(1, 9)], &[(1, 2)], &[]), Some(66));
            assert_eq!(max_len(&[(5, 6)], &[(1, 1)], &[]), Some(64));
            assert_eq!(max_len(&[(1, 2)], &[(3, 4)], &[]), Some(64));
            assert_eq!(max_len(&[(5, 2)], &[(1, 2)], &[]), Some(64));
            assert_eq!(max_len(&[(1, 4)], &[(5, 2)], &[]), Some(64));
            assert_eq!(max_len(&[(1, 7)], &[], &[1, 8]), Some(65));
            assert_eq!(max_len(&[], &[(1, 1)], &[2, 8]), Some(66));
            assert_eq!(max_len(&[], &[(3, 8)], &[2, 8]), Some(72));
            assert_eq!(max_len(&[], &[], &[2, 4]), Some(68));
            assert_eq!(max_len(&[], &[], &[4, 2]), Some(68));
        }

        #[test]
        fn handles_non_str_and_serialize_contracts() {
            let de = de_generator();
            let ser = ser_generator();
            assert_eq!(
                Value::from(str_normalized_schemars(
                    &Schema::Empty,
                    &[],
                    &[],
                    &[],
                    Some(StrSchemaTrim::Unicode),
                    None,
                    &de,
                )),
                json!(false)
            );
            assert_eq!(
                Value::from(str_normalized_schemars(
                    &Schema::Opaque,
                    &[],
                    &[],
                    &[],
                    None,
                    Some(StrSchemaCase::Lower),
                    &ser,
                )),
                json!(true)
            );

            let lower_schema = str_schema(1, Some(4), 0, None, CharSet::ASCII_LOWERCASE);
            let ser_discrete = Value::from(str_normalized_schemars(
                &lower_schema,
                &[],
                &[(1, 4)],
                &[2, 4],
                Some(StrSchemaTrim::Unicode),
                Some(StrSchemaCase::Lower),
                &ser,
            ));
            assert_eq!(ser_discrete["pattern"], json!("^[a-z]*$"));
            assert_eq!(
                ser_discrete["anyOf"],
                json!([{"minLength": 2, "maxLength": 2}, {"minLength": 4, "maxLength": 4}])
            );

            let ser_plain = Value::from(str_normalized_schemars(
                &lower_schema,
                &[],
                &[(1, 4)],
                &[],
                Some(StrSchemaTrim::Unicode),
                Some(StrSchemaCase::Lower),
                &ser,
            ));
            assert_eq!(ser_plain["minLength"], json!(1));
            assert_eq!(ser_plain["maxLength"], json!(4));
            assert_eq!(ser_plain["pattern"], json!("^[a-z]*$"));

            let non_ascii_schema = str_schema(1, None, 1, Some(7), CharSet::ANY);
            let ser_non_ascii_discrete = Value::from(str_normalized_schemars(
                &non_ascii_schema,
                &[(1, 7)],
                &[],
                &[1, 8],
                Some(StrSchemaTrim::Unicode),
                None,
                &ser,
            ));
            assert_eq!(ser_non_ascii_discrete["minLength"], json!(1));
            assert_eq!(ser_non_ascii_discrete["maxLength"], json!(7));
            assert!(ser_non_ascii_discrete.get("anyOf").is_none());
        }

        #[test]
        fn case_only_deserialize_widens_ascii_letters_and_preserves_lengths() {
            let de = de_generator();

            let lower_unconstrained = str_schema(
                1,
                Some(3),
                0,
                None,
                CharSet { ascii_mask: !CharSet::ASCII_UPPERCASE.ascii_mask, allow_non_ascii: true },
            );
            let val = Value::from(str_normalized_schemars(
                &lower_unconstrained,
                &[],
                &[(1, 3)],
                &[],
                None,
                Some(StrSchemaCase::Lower),
                &de,
            ));
            assert_eq!(val["minLength"], json!(1));
            assert_eq!(val["maxLength"], json!(3));
            assert!(val.get("pattern").is_none());

            let val_non_ascii_discrete = Value::from(str_normalized_schemars(
                &lower_unconstrained,
                &[],
                &[(1, 3)],
                &[2, 4],
                None,
                Some(StrSchemaCase::Lower),
                &de,
            ));
            assert_eq!(val_non_ascii_discrete["minLength"], json!(1));
            assert!(val_non_ascii_discrete.get("anyOf").is_none());

            let upper_discrete = str_schema(2, Some(4), 2, Some(4), CharSet::ASCII_UPPERCASE);
            let val_upper = Value::from(str_normalized_schemars(
                &upper_discrete,
                &[(2, 4)],
                &[(2, 4)],
                &[2, 4],
                None,
                Some(StrSchemaCase::Upper),
                &de,
            ));
            assert_eq!(val_upper["pattern"], json!("^[A-Za-z]*$"));
            assert_eq!(
                val_upper["anyOf"],
                json!([{"minLength": 2, "maxLength": 2}, {"minLength": 4, "maxLength": 4}])
            );

            let uncapped = str_schema(1, None, 0, None, CharSet::ASCII_LOWERCASE);
            let val_uncapped = Value::from(str_normalized_schemars(
                &uncapped,
                &[],
                &[],
                &[],
                None,
                Some(StrSchemaCase::Lower),
                &de,
            ));
            assert_eq!(val_uncapped["minLength"], json!(1));
            assert!(val_uncapped.get("maxLength").is_none());
            assert_eq!(val_uncapped["pattern"], json!("^[A-Za-z]*$"));

            let zero_max_bytes = str_schema(0, None, 0, Some(0), CharSet::ANY);
            let val_zero = Value::from(str_normalized_schemars(
                &zero_max_bytes,
                &[(0, 0)],
                &[],
                &[],
                None,
                None,
                &de,
            ));
            assert_eq!(val_zero["minLength"], json!(0));
            assert_eq!(val_zero["maxLength"], json!(0));
            assert!(val_zero.get("pattern").is_none());

            let forced_ascii = str_schema(2, Some(2), 0, Some(2), CharSet::ANY);
            let val_forced = Value::from(str_normalized_schemars(
                &forced_ascii,
                &[(0, 2)],
                &[(2, 2)],
                &[2],
                None,
                Some(StrSchemaCase::Lower),
                &de,
            ));
            assert_eq!(val_forced["minLength"], json!(2));
            assert_eq!(val_forced["maxLength"], json!(2));
            assert!(val_forced["pattern"].as_str().is_some());
        }

        #[test]
        fn trim_deserialize_caps_and_minima() {
            let de = de_generator();

            let empty_charset = str_schema(0, Some(0), 0, Some(0), CharSet::EMPTY);
            let empty_val = Value::from(str_normalized_schemars(
                &empty_charset,
                &[],
                &[(0, 2)],
                &[],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert_eq!(empty_val["minLength"], json!(0));
            assert_eq!(empty_val["maxLength"], json!(66));
            assert_eq!(
                empty_val["pattern"],
                json!(
                    r"^[\x09-\x0d \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]*$"
                )
            );

            let bytes_and_chars_byte_tight = str_schema(1, Some(2), 1, Some(4), CharSet::ANY);
            let byte_tight_val = Value::from(str_normalized_schemars(
                &bytes_and_chars_byte_tight,
                &[(1, 4)],
                &[(1, 2)],
                &[],
                Some(StrSchemaTrim::Ascii),
                None,
                &de,
            ));
            assert_eq!(byte_tight_val["minLength"], json!(1));
            assert_eq!(byte_tight_val["maxLength"], json!(68));

            let bytes_and_chars_char_tight = str_schema(1, Some(2), 1, Some(9), CharSet::ANY);
            let char_tight_val = Value::from(str_normalized_schemars(
                &bytes_and_chars_char_tight,
                &[(1, 9)],
                &[(1, 2)],
                &[],
                Some(StrSchemaTrim::Ascii),
                None,
                &de,
            ));
            assert_eq!(char_tight_val["minLength"], json!(1));
            assert_eq!(char_tight_val["maxLength"], json!(66));

            let uncapped = str_schema(1, None, 0, None, CharSet::ANY);
            let uncapped_val = Value::from(str_normalized_schemars(
                &uncapped,
                &[],
                &[],
                &[],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert_eq!(uncapped_val["minLength"], json!(1));
            assert!(uncapped_val.get("maxLength").is_none());
        }

        #[test]
        fn trim_deserialize_discrete_lengths() {
            let de = de_generator();

            let discrete_filtered = str_schema(0, None, 1, Some(7), CharSet::ANY);
            let filt_val = Value::from(str_normalized_schemars(
                &discrete_filtered,
                &[(1, 7)],
                &[],
                &[1, 8],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert_eq!(filt_val["minLength"], json!(1));
            assert_eq!(filt_val["maxLength"], json!(65));
            assert!(filt_val.get("pattern").is_none());

            let discrete_min_raised = str_schema(3, Some(8), 2, Some(8), CharSet::ASCII_LOWERCASE);
            let raised_val = Value::from(str_normalized_schemars(
                &discrete_min_raised,
                &[],
                &[(3, 8)],
                &[2, 8],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert_eq!(raised_val["minLength"], json!(8));
            assert_eq!(raised_val["maxLength"], json!(72));

            let non_ascii_only =
                str_schema(0, None, 2, Some(4), CharSet { ascii_mask: 0, allow_non_ascii: true });
            let na_val = Value::from(str_normalized_schemars(
                &non_ascii_only,
                &[(2, 4)],
                &[],
                &[1, 2, 4],
                Some(StrSchemaTrim::Ascii),
                None,
                &de,
            ));
            assert_eq!(na_val["minLength"], json!(1));
            assert_eq!(na_val["maxLength"], json!(68));

            let na_uni_val = Value::from(str_normalized_schemars(
                &non_ascii_only,
                &[(2, 4)],
                &[],
                &[],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert!(na_uni_val["pattern"].as_str().unwrap().contains("(?:["));

            let ascii_chars_tight = str_schema(1, Some(1), 1, Some(4), CharSet::ASCII_LOWERCASE);
            let act_val = Value::from(str_normalized_schemars(
                &ascii_chars_tight,
                &[(1, 4)],
                &[(1, 1)],
                &[1, 2],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert_eq!(act_val["minLength"], json!(1));
            assert_eq!(act_val["maxLength"], json!(66));

            let empty_discrete_zero = str_schema(0, Some(2), 0, None, CharSet::EMPTY);
            let ez_val = Value::from(str_normalized_schemars(
                &empty_discrete_zero,
                &[],
                &[(0, 2)],
                &[0, 2],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert_eq!(ez_val["minLength"], json!(0));
            assert_eq!(ez_val["maxLength"], json!(66));

            let impossible_discrete = str_schema(2, Some(3), 1, Some(3), CharSet::ASCII_LOWERCASE);
            let imp_val = Value::from(str_normalized_schemars(
                &impossible_discrete,
                &[(1, 3)],
                &[(2, 3)],
                &[0, 4],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert_eq!(imp_val, json!(false));
        }

        #[test]
        fn trim_patterns_are_unambiguous_and_escape_special_ascii_chars() {
            let de = de_generator();

            let printable = str_schema(1, Some(16), 0, None, CharSet::PRINTABLE_LINE);
            let uni_p = Value::from(str_normalized_schemars(
                &printable,
                &[],
                &[(1, 16)],
                &[],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert_eq!(
                uni_p["pattern"],
                json!(
                    r"^[\x09-\x0d \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]*(?:[!-~](?:[ ]*[!-~])*[\x09-\x0d \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]*)?$"
                )
            );

            let ascii_p = Value::from(str_normalized_schemars(
                &printable,
                &[],
                &[(1, 16)],
                &[],
                Some(StrSchemaTrim::Ascii),
                None,
                &de,
            ));
            assert_eq!(
                ascii_p["pattern"],
                json!(r"^[\x09\x0a\x0c\x0d ]*(?:[!-~](?:[ ]*[!-~])*[\x09\x0a\x0c\x0d ]*)?$")
            );

            let non_ascii_overlap = str_schema(
                1,
                Some(8),
                0,
                None,
                CharSet { ascii_mask: !CharSet::ASCII_UPPERCASE.ascii_mask, allow_non_ascii: true },
            );
            let nao_uni = Value::from(str_normalized_schemars(
                &non_ascii_overlap,
                &[],
                &[(1, 8)],
                &[],
                Some(StrSchemaTrim::Unicode),
                None,
                &de,
            ));
            assert!(nao_uni["pattern"].as_str().unwrap().contains("(?:["));

            let bracket_chars = CharSet::literal('-')
                .union(CharSet::literal('['))
                .union(CharSet::literal(']'))
                .union(CharSet::literal('\x01'))
                .union(CharSet::literal('\x02'))
                .union(CharSet::literal('\x7f'));
            let bracket_val = Value::from(str_normalized_schemars(
                &str_schema(0, Some(4), 0, None, bracket_chars),
                &[],
                &[(0, 4)],
                &[],
                Some(StrSchemaTrim::Ascii),
                None,
                &de,
            ));
            let bracket_pat = bracket_val["pattern"].as_str().unwrap();
            assert!(bracket_pat.contains(r"\x01\x02"));
            assert!(bracket_pat.contains(r"\-\[\]\x7f"));

            let escape_chars = CharSet::literal('\\').union(CharSet::literal('^'));
            let escape_val = Value::from(str_normalized_schemars(
                &str_schema(0, Some(4), 0, None, escape_chars),
                &[],
                &[(0, 4)],
                &[],
                Some(StrSchemaTrim::Ascii),
                None,
                &de,
            ));
            let escape_pat = escape_val["pattern"].as_str().unwrap();
            assert!(escape_pat.contains(r"\\\^"));
        }

        #[cfg(feature = "regex")]
        #[test]
        fn trim_pattern_matches_exact_trimmed_language_on_small_strings() {
            use alloc::string::String;
            use alloc::vec::Vec;

            let de = de_generator();
            let alphabet = [' ', '\t', '\u{000b}', '\u{0085}', 'a', 'A', '\x01', 'é'];
            let cases = [
                (CharSet::PRINTABLE_LINE, StrSchemaTrim::Unicode, None),
                (CharSet::PRINTABLE_LINE, StrSchemaTrim::Ascii, None),
                (CharSet::ASCII_LOWERCASE, StrSchemaTrim::Unicode, Some(StrSchemaCase::Lower)),
                (CharSet::ASCII_UPPERCASE, StrSchemaTrim::Ascii, Some(StrSchemaCase::Upper)),
                (
                    CharSet {
                        ascii_mask: !CharSet::ASCII_UPPERCASE.ascii_mask,
                        allow_non_ascii: true,
                    },
                    StrSchemaTrim::Unicode,
                    None,
                ),
                (CharSet { ascii_mask: 0, allow_non_ascii: true }, StrSchemaTrim::Ascii, None),
                (CharSet::literal(' '), StrSchemaTrim::Unicode, None),
            ];
            let mut small_strings = alloc::vec![String::new()];
            let mut frontier = alloc::vec![String::new()];
            for _ in 0..4 {
                let mut next = Vec::new();
                for prefix in &frontier {
                    for &ch in &alphabet {
                        let mut s = prefix.clone();
                        s.push(ch);
                        small_strings.push(s.clone());
                        next.push(s);
                    }
                }
                frontier = next;
            }
            for (charset, trim, case) in cases {
                let val = Value::from(str_normalized_schemars(
                    &str_schema(0, Some(16), 0, None, charset),
                    &[],
                    &[(0, 16)],
                    &[],
                    Some(trim),
                    case,
                    &de,
                ));
                let pat = val["pattern"].as_str().unwrap();
                let re = regex::Regex::new(pat).unwrap();
                for s in &small_strings {
                    let trimmed = match trim {
                        StrSchemaTrim::Unicode => s.trim(),
                        StrSchemaTrim::Ascii => s.trim_ascii(),
                    };
                    let folded = match case {
                        Some(StrSchemaCase::Lower) => trimmed.to_ascii_lowercase(),
                        Some(StrSchemaCase::Upper) => trimmed.to_ascii_uppercase(),
                        None => String::from(trimmed),
                    };
                    let expected = folded.chars().all(|c| charset.contains(c));
                    assert_eq!(re.is_match(s), expected, "pattern={pat} input={s:?}");
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod schema_to_schemars {
        use alloc::vec;

        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::schema_to_schemars;
        use crate::algebra::{CharSet, Schema};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_bounds_across_all_schema_variants(
                any_schema in any::<Schema>(),
                min_i in -10_000_i128..=0_i128,
                span_i in 0_i128..=10_000_i128,
                min_f in -1000.0_f64..=0.0_f64,
                span_f in 0.0_f64..=1000.0_f64,
                a in 0_usize..=100_usize,
                b in 0_usize..=100_usize,
            ) {
                let rendered_any = schema_to_schemars(&any_schema);
                prop_assert_eq!(
                    rendered_any.as_bool() == Some(true),
                    matches!(any_schema, Schema::Opaque)
                );
                prop_assert_eq!(schema_to_schemars(&Schema::Empty), JsonSchemaVal::from(false));
                prop_assert_eq!(schema_to_schemars(&Schema::Opaque), JsonSchemaVal::from(true));

                let max_i = min_i + span_i;
                let int_val = Value::from(schema_to_schemars(&Schema::IntInterval { min: min_i, max: max_i }));
                if let Some(obj) = int_val.as_object() {
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("integer")));
                    prop_assert_eq!(obj.get("minimum"), Some(&Value::from(i64::try_from(min_i).unwrap())));
                    prop_assert_eq!(obj.get("maximum"), Some(&Value::from(i64::try_from(max_i).unwrap())));
                } else {
                    prop_assert!(false);
                }

                let nz_min = -(min_i.abs() + 1);
                let nz_max = max_i.abs() + 1;
                let nz_val = Value::from(schema_to_schemars(&Schema::NonZeroIntInterval {
                    min: nz_min,
                    max: nz_max,
                }));
                let nz_obj = nz_val.as_object().unwrap();
                prop_assert_eq!(nz_obj.get("type"), Some(&Value::from("integer")));
                prop_assert_eq!(&nz_obj["not"]["const"], &Value::from(0_i64));

                // Cover u64-exact (> i64::MAX) and i128-f64 fallback arms.
                let wide_u64 = Value::from(schema_to_schemars(&Schema::IntInterval {
                    min: i128::from(i64::MAX) + 1,
                    max: i128::from(u64::MAX),
                }));
                prop_assert_eq!(
                    wide_u64.as_object().unwrap().get("maximum"),
                    Some(&Value::from(u64::MAX))
                );
                let wide_i128 = Value::from(schema_to_schemars(&Schema::IntInterval {
                    min: i128::MIN,
                    max: i128::MAX,
                }));
                prop_assert!(
                    wide_i128.as_object().unwrap()["minimum"].as_f64().unwrap()
                        <= wide_i128.as_object().unwrap()["maximum"].as_f64().unwrap()
                );

                let max_f = min_f + span_f;
                let flt_val = Value::from(schema_to_schemars(&Schema::FloatInterval { min: min_f, max: max_f }));
                if let Some(obj) = flt_val.as_object() {
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("number")));
                    prop_assert!(obj["minimum"].as_f64().unwrap() <= obj["maximum"].as_f64().unwrap());
                } else {
                    prop_assert!(false);
                }

                #[allow(clippy::cast_possible_truncation)]
                let f32_val = Value::from(schema_to_schemars(&Schema::Float32Interval {
                    min: min_f as f32,
                    max: max_f as f32,
                }));
                let f32_obj = f32_val.as_object().unwrap();
                prop_assert_eq!(f32_obj.get("type"), Some(&Value::from("number")));
                prop_assert!(
                    f32_obj["minimum"].as_f64().unwrap() <= f32_obj["maximum"].as_f64().unwrap()
                );

                // Empty charset always clamps maxLength to 0.
                let empty_cs_val = Value::from(schema_to_schemars(&Schema::Str {
                    min_chars: 0,
                    max_chars: Some(a + 1),
                    min_bytes: 0,
                    max_bytes: None,
                    charset: CharSet::EMPTY,
                    opaque: false,
                }));
                prop_assert_eq!(
                    empty_cs_val.as_object().unwrap().get("maxLength"),
                    Some(&Value::from(0_u32))
                );

                // Non-ASCII string: sound UTF-8 char bounds derived from byte limits.
                let unicode_some = Value::from(schema_to_schemars(&Schema::Str {
                    min_chars: a,
                    max_chars: Some(a + b),
                    min_bytes: a + 5,
                    max_bytes: Some(b),
                    charset: CharSet::ANY,
                    opaque: false,
                }));
                if let Some(obj) = unicode_some.as_object() {
                    let exp_min = a.max((a + 5).div_ceil(4));
                    let exp_max = (a + b).min(b);
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                    prop_assert_eq!(obj.get("minLength"), Some(&Value::from(exp_min)));
                    prop_assert_eq!(obj.get("maxLength"), Some(&Value::from(exp_max)));
                    let forced_ascii = exp_min >= b && b > 0;
                    prop_assert_eq!(
                        obj.get("pattern"),
                        if forced_ascii { Some(&Value::from("^[\0-\x7f]*$")) } else { None }
                    );
                } else {
                    prop_assert!(false);
                }

                // Non-ASCII-only charset (min_bpc = 2) halves max_bytes and emits negated ASCII pattern.
                let non_ascii = CharSet { ascii_mask: 0, allow_non_ascii: true };
                let max_b_na = 2 * a + b + 2;
                let na_val = Value::from(schema_to_schemars(&Schema::Str {
                    min_chars: a,
                    max_chars: None,
                    min_bytes: b,
                    max_bytes: Some(max_b_na),
                    charset: non_ascii,
                    opaque: false,
                }));
                if let Some(obj) = na_val.as_object() {
                    prop_assert_eq!(obj.get("minLength"), Some(&Value::from(a.max(b.div_ceil(4)))));
                    prop_assert_eq!(obj.get("maxLength"), Some(&Value::from(max_b_na / 2)));
                    prop_assert_eq!(obj.get("pattern"), Some(&Value::from("^[^\0-\x7f]*$")));
                } else {
                    prop_assert!(false);
                }

                // Exact-byte-equals-min-chars positive bound forces ASCII-only pattern; 0 does not.
                let exact_ascii = Value::from(schema_to_schemars(&Schema::Str {
                    min_chars: a + 1,
                    max_chars: Some(a + 1),
                    min_bytes: a + 1,
                    max_bytes: Some(a + 1),
                    charset: CharSet::ANY,
                    opaque: false,
                }));
                prop_assert_eq!(
                    exact_ascii.as_object().unwrap().get("pattern"),
                    Some(&Value::from("^[\0-\x7f]*$"))
                );
                let zero_max = Value::from(schema_to_schemars(&Schema::Str {
                    min_chars: 0,
                    max_chars: Some(0),
                    min_bytes: 0,
                    max_bytes: Some(0),
                    charset: CharSet::ANY,
                    opaque: false,
                }));
                prop_assert_eq!(zero_max.as_object().unwrap().get("pattern"), None);

                // ASCII string across all 4 (max_chars, max_bytes) option combinations.
                let expected_min = Value::from(u32::try_from(a.max(b)).unwrap());
                for (max_c, max_b, exp_max) in [
                    (Some(a), Some(b), Some(Value::from(u32::try_from(a.min(b)).unwrap()))),
                    (Some(a), None, Some(Value::from(u32::try_from(a).unwrap()))),
                    (None, Some(b), Some(Value::from(u32::try_from(b).unwrap()))),
                    (None, None, None),
                ] {
                    let s_val = Value::from(schema_to_schemars(&Schema::Str {
                        min_chars: a,
                        max_chars: max_c,
                        min_bytes: b,
                        max_bytes: max_b,
                        charset: CharSet::ASCII_LOWERCASE,
                        opaque: false,
                    }));
                    if let Some(obj) = s_val.as_object() {
                        prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                        prop_assert_eq!(obj.get("minLength"), Some(&expected_min));
                        prop_assert_eq!(obj.get("maxLength"), exp_max.as_ref());
                        prop_assert!(obj.get("pattern").is_some());
                    } else {
                        prop_assert!(false);
                    }
                }

                // ClosedSet, Seq (Some + None), Map (Some + None).
                let cs_val = Value::from(schema_to_schemars(&Schema::ClosedSet {
                    variants: vec!["x", "y"],
                    opaque: false,
                }));
                if let Some(obj) = cs_val.as_object() {
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                    prop_assert_eq!(obj["enum"].as_array().unwrap().len(), 2);
                } else {
                    prop_assert!(false);
                }

                for (max_items, unique_items) in [(Some(a + b), true), (None, false)] {
                    let seq_val = Value::from(schema_to_schemars(&Schema::Seq {
                        min_items: a,
                        max_items,
                        unique_items,
                    }));
                    if let Some(obj) = seq_val.as_object() {
                        prop_assert_eq!(obj.get("type"), Some(&Value::from("array")));
                        prop_assert_eq!(obj.get("minItems"), Some(&Value::from(u32::try_from(a).unwrap())));
                        let expected_max = max_items.map(|m| Value::from(u32::try_from(m).unwrap()));
                        prop_assert_eq!(obj.get("maxItems"), expected_max.as_ref());
                        prop_assert_eq!(obj.get("uniqueItems"), None);
                    } else {
                        prop_assert!(false);
                    }
                }

                for max_entries in [Some(a + b), None] {
                    let map_val = Value::from(schema_to_schemars(&Schema::Map { min_entries: a, max_entries }));
                    if let Some(obj) = map_val.as_object() {
                        prop_assert_eq!(obj.get("type"), Some(&Value::from("object")));
                        prop_assert_eq!(obj.get("minProperties"), Some(&Value::from(a)));
                        let expected_max = max_entries.map(Value::from);
                        prop_assert_eq!(obj.get("maxProperties"), expected_max.as_ref());
                    } else {
                        prop_assert!(false);
                    }
                }
            }
        }
    }

    mod str_discrete_lens_schemars {
        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::str_discrete_lens_schemars;
        use crate::algebra::{CharSet, Schema};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn emits_exact_length_or_any_of_branches_for_discrete_ascii_lengths(
                a in 1_usize..=32_usize,
                delta in 1_usize..=32_usize,
            ) {
                let b = a + delta;
                let base = Schema::Str {
                    min_chars: a,
                    max_chars: Some(b),
                    min_bytes: a,
                    max_bytes: Some(b),
                    charset: CharSet::ASCII_HEX_DIGIT,
                    opaque: false,
                };
                prop_assert_eq!(str_discrete_lens_schemars(&base, &[]), JsonSchemaVal::from(false));
                prop_assert_eq!(
                    str_discrete_lens_schemars(&Schema::Opaque, &[a, b]),
                    JsonSchemaVal::from(true)
                );

                let single = Value::from(str_discrete_lens_schemars(&base, &[a]));
                let s_obj = single.as_object().unwrap();
                prop_assert_eq!(s_obj.get("minLength"), Some(&Value::from(a)));
                prop_assert_eq!(s_obj.get("maxLength"), Some(&Value::from(a)));
                prop_assert_eq!(s_obj.get("anyOf"), None);

                let multi = Value::from(str_discrete_lens_schemars(&base, &[a, b]));
                let m_obj = multi.as_object().unwrap();
                prop_assert_eq!(m_obj.get("minLength"), None);
                prop_assert_eq!(m_obj.get("maxLength"), None);
                prop_assert_eq!(m_obj.get("pattern"), Some(&Value::from("^[0-9A-Fa-f]*$")));
                let branches = m_obj["anyOf"].as_array().unwrap();
                prop_assert_eq!(branches.len(), 2);
                prop_assert_eq!(&branches[0]["minLength"], &Value::from(a));
                prop_assert_eq!(&branches[0]["maxLength"], &Value::from(a));
                prop_assert_eq!(&branches[1]["minLength"], &Value::from(b));
                prop_assert_eq!(&branches[1]["maxLength"], &Value::from(b));

                let filtered = Value::from(str_discrete_lens_schemars(&base, &[0, a, b + 5]));
                prop_assert_eq!(filtered.get("minLength"), Some(&Value::from(a)));
                prop_assert_eq!(filtered.get("maxLength"), Some(&Value::from(a)));
                prop_assert_eq!(filtered.get("anyOf"), None);
                prop_assert_eq!(
                    str_discrete_lens_schemars(&base, &[0, b + 5]),
                    JsonSchemaVal::from(false)
                );
            }
        }
    }

    mod singleton_date_field_schemars {
        use proptest::prelude::*;
        use serde_json::Value;

        use super::super::singleton_date_field_schemars;
        use crate::boundary::date::ymd_to_ce_days;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn matches_canonical_calendar_encoding_across_all_year_bands(
                year in -20_000_i32..=20_000_i32,
                month in 1_u32..=12_u32,
                day in 1_u32..=28_u32,
            ) {
                let ce = ymd_to_ce_days(year, month, day).unwrap();
                let val = Value::from(singleton_date_field_schemars(ce));
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                let expected_iso = if year < 0 {
                    alloc::format!("-{:04}-{month:02}-{day:02}", year.unsigned_abs())
                } else if year > 9999 {
                    alloc::format!("+{year:05}-{month:02}-{day:02}")
                } else {
                    alloc::format!("{year:04}-{month:02}-{day:02}")
                };
                prop_assert_eq!(obj.get("const"), Some(&Value::String(expected_iso.clone())));
                prop_assert_eq!(
                    obj.get("format"),
                    if (0..=9999).contains(&year) { Some(&Value::from("date")) } else { None }
                );
                #[cfg(feature = "chrono")]
                {
                    let nd = chrono::NaiveDate::from_num_days_from_ce_opt(ce).unwrap();
                    prop_assert_eq!(
                        serde_json::to_string(&nd).unwrap(),
                        serde_json::to_string(&expected_iso).unwrap()
                    );
                }

                // Deterministically hit exact boundary years -1, 0, 1900, 2000-02-29 (doe=146096), 9999, 10000.
                for (y, m, d, expected, expect_fmt) in [
                    (-10_000, 1, 1, "-10000-01-01", false),
                    (-1, 12, 31, "-0001-12-31", false),
                    (0, 1, 1, "0000-01-01", true),
                    (1900, 3, 1, "1900-03-01", true),
                    (2000, 2, 29, "2000-02-29", true),
                    (2024, 2, 29, "2024-02-29", true),
                    (9999, 12, 31, "9999-12-31", true),
                    (10_000, 1, 1, "+10000-01-01", false),
                ] {
                    let b_ce = ymd_to_ce_days(y, m, d).unwrap();
                    let b_val = Value::from(singleton_date_field_schemars(b_ce));
                    let b_obj = b_val.as_object().unwrap();
                    prop_assert_eq!(b_obj.get("const"), Some(&Value::from(expected)));
                    prop_assert_eq!(
                        b_obj.get("format"),
                        if expect_fmt { Some(&Value::from("date")) } else { None }
                    );
                }
            }
        }
    }

    mod model_object_schemars {
        use alloc::vec::Vec;

        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_object_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn marks_all_fields_required_and_closed(flag in any::<bool>()) {
                let fields: Vec<(&str, JsonSchemaVal)> = alloc::vec![
                    ("first", JsonSchemaVal::from(flag)),
                    ("second", JsonSchemaVal::from(!flag)),
                ];
                let val = Value::from(model_object_schemars(&fields));
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("object")));
                prop_assert_eq!(obj.get("additionalProperties"), Some(&Value::from(false)));
                prop_assert_eq!(obj["required"].as_array().unwrap().len(), 2);
                prop_assert_eq!(&obj["properties"]["first"], &Value::from(flag));
                prop_assert_eq!(&obj["properties"]["second"], &Value::from(!flag));
            }
        }
    }

    #[cfg(feature = "uuid")]
    mod uuid_version_schemars {
        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::uuid_version_schemars;

        #[test]
        fn emits_uuid_format_and_exact_version_pattern() {
            const BUILDERS: [(u8, fn() -> JsonSchemaVal); 7] = [
                (1, uuid_version_schemars::<1>),
                (3, uuid_version_schemars::<3>),
                (4, uuid_version_schemars::<4>),
                (5, uuid_version_schemars::<5>),
                (6, uuid_version_schemars::<6>),
                (7, uuid_version_schemars::<7>),
                (8, uuid_version_schemars::<8>),
            ];
            proptest::test_runner::TestRunner::new(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })
            .run(&proptest::collection::vec(0..BUILDERS.len(), 1..=7), |indices| {
                for index in indices {
                    let (v, build) = BUILDERS[index];
                    let val = Value::from(build());
                    let obj = val.as_object().unwrap();
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("string")));
                    prop_assert_eq!(obj.get("format"), Some(&Value::from("uuid")));
                    prop_assert_eq!(obj.get("minLength"), Some(&Value::from(36)));
                    prop_assert_eq!(obj.get("maxLength"), Some(&Value::from(36)));
                    let pat = obj.get("pattern").unwrap().as_str().unwrap();
                    let expected_frag = alloc::format!("-{v}[0-9a-fA-F]{{3}}-[89abAB]");
                    prop_assert!(pat.contains(&expected_frag));
                }
                Ok(())
            })
            .unwrap();
        }
    }

    mod model_schema_guarded {
        use alloc::borrow::Cow;
        use alloc::string::String;

        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::{SchemarsGenerator, model_schema_guarded};

        struct PropNode;

        impl schemars::JsonSchema for PropNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropNode")
            }

            fn json_schema(generator: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(generator, |g| {
                    let inner = Self::json_schema(g);
                    let mut obj = Map::new();
                    obj.insert(String::from("type"), Value::from("object"));
                    obj.insert(String::from("self_ref"), Value::from(inner));
                    JsonSchemaVal::from(obj)
                })
            }
        }

        struct PropDirectSubNode;

        impl schemars::JsonSchema for PropDirectSubNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropDirectSubNode")
            }

            fn json_schema(generator: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(generator, |g| {
                    let sub = g.subschema_for::<Self>();
                    let direct_again = Self::json_schema(g);
                    let mut obj = Map::new();
                    obj.insert(String::from("type"), Value::from("object"));
                    obj.insert(String::from("sub"), Value::from(sub));
                    obj.insert(String::from("again"), Value::from(direct_again));
                    JsonSchemaVal::from(obj)
                })
            }
        }

        struct PropCollidingNever;

        impl schemars::JsonSchema for PropCollidingNever {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropDirectSubNode")
            }

            fn schema_id() -> Cow<'static, str> {
                Cow::Borrowed("verin_core::proptests::PropCollidingNever")
            }

            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::from(false)
            }
        }

        struct PropNestedProbe;

        impl schemars::JsonSchema for PropNestedProbe {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropDirectSubNode")
            }

            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(g, |outer_g| {
                    let mut inner_g = SchemarsGenerator::new(outer_g.settings().clone());
                    let inner_ref = model_schema_guarded::<Self>(&mut inner_g, |ig| {
                        let sub = ig.subschema_for::<Self>();
                        let mut m = Map::new();
                        m.insert(String::from("sub"), Value::from(sub));
                        JsonSchemaVal::from(m)
                    });
                    let mut obj = Map::new();
                    obj.insert(String::from("type"), Value::from("object"));
                    obj.insert(String::from("inner"), Value::from(inner_ref));
                    JsonSchemaVal::from(obj)
                })
            }
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn always_terminates_and_removes_sentinel() {
            proptest::test_runner::TestRunner::new(proptest::test_runner::Config {
                cases: 8,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })
            .run(&proptest::collection::vec(0_u8..6, 4..=9), |modes| {
                for mode in modes {
                    let mut generator = SchemarsGenerator::default();
                    match mode {
                        0 => {
                            let sub = Value::from(generator.subschema_for::<PropNode>());
                            prop_assert_eq!(&sub["$ref"], &Value::from("#/$defs/PropNode"));
                            prop_assert_eq!(
                                &generator.definitions()["PropNode"]["self_ref"]["$ref"],
                                &Value::from("#/$defs/PropNode")
                            );
                            prop_assert_eq!(generator.definitions().len(), 1);
                        }
                        1 => {
                            let root = Value::from(generator.into_root_schema_for::<PropNode>());
                            prop_assert_eq!(&root["self_ref"]["$ref"], &Value::from("#"));
                            prop_assert!(root.get("$defs").is_none());
                        }
                        2 => {
                            let direct = Value::from(
                                <PropDirectSubNode as schemars::JsonSchema>::json_schema(
                                    &mut generator,
                                ),
                            );
                            prop_assert_eq!(&direct["type"], &Value::from("object"));
                            prop_assert_eq!(
                                &direct["sub"]["$ref"],
                                &Value::from("#/$defs/PropDirectSubNode")
                            );
                            prop_assert_eq!(
                                &direct["again"]["$ref"],
                                &Value::from("#/$defs/PropDirectSubNode")
                            );
                            prop_assert_eq!(
                                &generator.definitions()["PropDirectSubNode"]["type"],
                                &Value::from("object")
                            );
                        }
                        3 => {
                            let direct_dummy = Value::from(
                                <PropNode as schemars::JsonSchema>::json_schema(&mut generator),
                            );
                            prop_assert_eq!(
                                &direct_dummy["self_ref"]["$ref"],
                                &Value::from("#/$defs/PropNode")
                            );
                            prop_assert_eq!(
                                &generator.definitions()["PropNode"]["type"],
                                &Value::from("object")
                            );
                        }
                        4 => {
                            let mut inline_gen = schemars::generate::SchemaSettings::default()
                                .with(|s| s.inline_subschemas = true)
                                .into_generator();
                            let inlined = Value::from(
                                <PropNode as schemars::JsonSchema>::json_schema(&mut inline_gen),
                            );
                            prop_assert_eq!(
                                &inlined["self_ref"]["$ref"],
                                &Value::from("#/$defs/PropNode")
                            );
                        }
                        _ => {
                            let mut draft7 =
                                schemars::generate::SchemaSettings::draft07().into_generator();
                            drop(draft7.subschema_for::<PropCollidingNever>());
                            let col = Value::from(
                                <PropDirectSubNode as schemars::JsonSchema>::json_schema(
                                    &mut draft7,
                                ),
                            );
                            prop_assert_eq!(
                                &col["sub"]["$ref"],
                                &Value::from("#/definitions/PropDirectSubNode2")
                            );
                            prop_assert_eq!(
                                &col["again"]["$ref"],
                                &Value::from("#/definitions/PropDirectSubNode2")
                            );
                            prop_assert_eq!(
                                &draft7.definitions()["PropDirectSubNode"],
                                &Value::Bool(false)
                            );
                            prop_assert_eq!(
                                &draft7.definitions()["PropDirectSubNode2"]["type"],
                                &Value::from("object")
                            );
                            let mut iso_gen = SchemarsGenerator::default();
                            drop(iso_gen.subschema_for::<PropCollidingNever>());
                            drop(iso_gen.subschema_for::<PropNestedProbe>());
                            prop_assert_eq!(
                                &iso_gen.definitions()["PropDirectSubNode"],
                                &Value::Bool(false)
                            );
                            prop_assert_eq!(
                                &iso_gen.definitions()["PropDirectSubNode2"]["type"],
                                &Value::from("object")
                            );
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
        }
    }

    mod field_schemars {
        use alloc::collections::BTreeMap;
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::borrow::Borrow;

        use proptest::prelude::*;
        use proptest::test_runner::{Config, TestRunner};
        use serde_json::json;

        use super::super::{
            SchemarsGenerator, field_map_schemars, field_rule_schemars, field_schemars,
            field_seq_schemars,
        };
        use crate::primitive::Within;

        type Row = Vec<bool>;
        type Table = BTreeMap<String, bool>;

        #[test]
        fn preserves_field_types_and_bounds() {
            let config = Config {
                cases: 64,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            };
            let item: fn(&bool) -> &bool = <bool as Borrow<bool>>::borrow;
            let rule: fn(&u8) -> &u8 = <u8 as Borrow<u8>>::borrow;
            let row: fn(&Row) -> &Row = <Row as Borrow<Row>>::borrow;
            let table: fn(&Table) -> &Table = <Table as Borrow<Table>>::borrow;

            TestRunner::new(config)
                .run(&(0_usize..9, 0_usize..9), |(min, extra)| {
                    let max = min + extra;
                    let generator = &mut SchemarsGenerator::default();
                    let boolean = json!({"type": "boolean"});

                    let plain = field_schemars(item, generator);
                    prop_assert_eq!(plain.as_value(), &boolean);
                    let ruled = field_rule_schemars::<Within<2, 5>, _, _>(rule);
                    prop_assert_eq!(&ruled.as_value()["maximum"], &json!(5));
                    let seq = field_seq_schemars(row, min, max, generator);
                    prop_assert_eq!(&seq.as_value()["items"], &boolean);
                    prop_assert_eq!(&seq.as_value()["maxItems"], &json!(max));
                    let map = field_map_schemars(table, min, max, generator);
                    prop_assert_eq!(&map.as_value()["additionalProperties"], &boolean);
                    prop_assert_eq!(&map.as_value()["maxProperties"], &json!(max));
                    Ok(())
                })
                .unwrap();
        }
    }

    mod model_map_schemars_for {
        use alloc::borrow::Cow;
        use alloc::string::String;

        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::{SchemarsGenerator, model_map_schemars_for, model_schema_guarded};

        struct PropDraft7Key;
        impl schemars::JsonSchema for PropDraft7Key {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropDraft7Key")
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                let mut obj = Map::new();
                obj.insert(String::from("type"), Value::from("integer"));
                obj.insert(String::from("minimum"), Value::from(2));
                obj.insert(String::from("maximum"), Value::from(4));
                JsonSchemaVal::from(obj)
            }
        }

        struct PropRecMapKey;
        impl schemars::JsonSchema for PropRecMapKey {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropRecMapKey")
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(g, |g| model_map_schemars_for::<Self, u8>(0, 2, g))
            }
        }

        struct PropNever;
        impl schemars::JsonSchema for PropNever {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropNever")
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::from(false)
            }
        }

        struct PropAlias<T>(core::marker::PhantomData<T>);
        impl<T: schemars::JsonSchema> schemars::JsonSchema for PropAlias<T> {
            fn schema_name() -> Cow<'static, str> {
                Cow::Owned(alloc::format!("PropAlias_{}", T::schema_name()))
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                g.subschema_for::<T>()
            }
        }

        struct PropSiblingNode;
        impl schemars::JsonSchema for PropSiblingNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropNodeCol")
            }
            fn schema_id() -> Cow<'static, str> {
                super::super::type_schema_id::<Self>()
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::try_from(
                    serde_json::json!({"type": "object", "properties": {"n": {"type": "integer"}}}),
                )
                .unwrap()
            }
        }

        struct PropRecAliasNode;
        impl schemars::JsonSchema for PropRecAliasNode {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropNodeCol")
            }
            fn schema_id() -> Cow<'static, str> {
                super::super::type_schema_id::<Self>()
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                model_schema_guarded::<Self>(g, |g| {
                    model_map_schemars_for::<PropAlias<Self>, u8>(0, 2, g)
                })
            }
        }

        struct PropSharedInt;
        impl schemars::JsonSchema for PropSharedInt {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropSharedCol")
            }
            fn schema_id() -> Cow<'static, str> {
                super::super::type_schema_id::<Self>()
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::try_from(serde_json::json!({"type": "integer"})).unwrap()
            }
        }

        struct PropSharedStr;
        impl schemars::JsonSchema for PropSharedStr {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropSharedCol")
            }
            fn schema_id() -> Cow<'static, str> {
                super::super::type_schema_id::<Self>()
            }
            fn json_schema(_: &mut SchemarsGenerator) -> JsonSchemaVal {
                JsonSchemaVal::try_from(serde_json::json!({"type": "string"})).unwrap()
            }
        }

        struct PropStrOrNever;
        impl schemars::JsonSchema for PropStrOrNever {
            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("PropStrOrNever")
            }
            fn json_schema(g: &mut SchemarsGenerator) -> JsonSchemaVal {
                let never = g.subschema_for::<PropNever>();
                let s = g.subschema_for::<PropSharedStr>();
                JsonSchemaVal::try_from(serde_json::json!({
                    "type": "string",
                    "anyOf": [Value::from(never), Value::from(s)]
                }))
                .unwrap()
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn builds_map_schema_from_generator_for_any_bounds(
                min in 0usize..=8,
                span in 0usize..=8,
            ) {
                let max = min + span;
                let mut generator = SchemarsGenerator::default();
                let val = Value::from(model_map_schemars_for::<u8, u16>(min, max, &mut generator));
                prop_assert_eq!(&val["type"], &Value::from("object"));
                prop_assert_eq!(&val["minProperties"], &Value::from(min));
                prop_assert_eq!(&val["maxProperties"], &Value::from(max));
                prop_assert_eq!(&val["additionalProperties"]["type"], &Value::from("integer"));
                prop_assert_eq!(&val["propertyNames"]["type"], &Value::from("string"));

                let mut draft7 = schemars::generate::SchemaSettings::draft07().into_generator();
                let d7 = Value::from(model_map_schemars_for::<PropDraft7Key, u8>(min, max, &mut draft7));
                prop_assert_eq!(
                    &d7["propertyNames"]["enum"],
                    &Value::Array(alloc::vec![Value::from("2"), Value::from("3"), Value::from("4")])
                );

                let mut custom = schemars::generate::SchemaSettings::openapi3().into_generator();
                drop(custom.subschema_for::<PropRecMapKey>());
                prop_assert_eq!(&custom.definitions()["PropRecMapKey"]["propertyNames"], &Value::Bool(false));

                let root_rec = Value::from(
                    schemars::generate::SchemaSettings::draft2020_12()
                        .into_generator()
                        .into_root_schema_for::<PropRecMapKey>(),
                );
                prop_assert_eq!(&root_rec["propertyNames"], &Value::Bool(false));

                let mut never_alias_gen = SchemarsGenerator::default();
                let never_alias_map = Value::from(model_map_schemars_for::<PropAlias<PropNever>, u8>(
                    min,
                    max,
                    &mut never_alias_gen,
                ));
                prop_assert_eq!(&never_alias_map["propertyNames"], &Value::Bool(false));

                let mut col_gen = SchemarsGenerator::default();
                drop(col_gen.subschema_for::<PropSiblingNode>());
                drop(col_gen.subschema_for::<PropRecAliasNode>());
                prop_assert_eq!(
                    &col_gen.definitions()["PropNodeCol"]["properties"]["n"]["type"],
                    &Value::from("integer")
                );
                prop_assert_eq!(
                    &col_gen.definitions()["PropNodeCol2"]["propertyNames"],
                    &Value::Bool(false)
                );
                let inline_alias = Value::from(
                    schemars::generate::SchemaSettings::draft2020_12()
                        .with(|s| s.inline_subschemas = true)
                        .into_generator()
                        .into_root_schema_for::<PropRecAliasNode>(),
                );
                prop_assert_eq!(&inline_alias["propertyNames"], &Value::Bool(false));

                let mut ns_gen = SchemarsGenerator::default();
                drop(ns_gen.subschema_for::<PropSharedInt>());
                let ns_map = Value::from(model_map_schemars_for::<PropStrOrNever, u8>(
                    min,
                    max,
                    &mut ns_gen,
                ));
                prop_assert_eq!(
                    &ns_map["propertyNames"]["anyOf"][1]["$ref"],
                    &Value::from("#/$defs/PropSharedCol2")
                );
            }
        }
    }

    mod domain_seq_schemars_with_unique {
        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::domain_seq_schemars_with_unique;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_bounds_uniqueness_and_item_schema(
                min in 0_usize..16,
                span in 0_usize..16,
                bounded in any::<bool>(),
                flag in any::<bool>(),
            ) {
                let max = bounded.then_some(min + span);
                let item_schema = JsonSchemaVal::from(flag);
                for unique in [false, true] {
                    let val = Value::from(domain_seq_schemars_with_unique(
                        min,
                        max,
                        unique,
                        item_schema.clone(),
                    ));
                    let obj = val.as_object().unwrap();
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("array")));
                    prop_assert_eq!(
                        obj.get("minItems"),
                        Some(&Value::from(u32::try_from(min).unwrap()))
                    );
                    let expected_max = max.map(|m| Value::from(u32::try_from(m).unwrap()));
                    let expected_unique = unique.then(|| Value::from(true));
                    prop_assert_eq!(obj.get("maxItems"), expected_max.as_ref());
                    prop_assert_eq!(obj.get("uniqueItems"), expected_unique.as_ref());
                    prop_assert_eq!(obj.get("items"), Some(&Value::from(item_schema.clone())));
                }
            }
        }
    }

    mod domain_seq_schemars {
        use alloc::string::String;

        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::domain_seq_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_optional_max_unique_and_items(
                min in 0_usize..=100_usize,
                span in 0_usize..=100_usize,
                first_unique in any::<bool>(),
                first_bounded in any::<bool>(),
                flag in any::<bool>(),
            ) {
                struct OpaqueElem;
                let mut m = Map::new();
                m.insert(String::from("type"), Value::from("integer"));
                let int_schema = JsonSchemaVal::from(m);
                // Each flag takes both values on the three injective types and on
                // the two non-injective types, and the five calls cover all four
                // (unique, bounded) pairs. The non-injective types see only two.
                let cases = [
                    (first_unique, first_bounded),
                    (!first_unique, first_bounded),
                    (first_unique, !first_bounded),
                    (!first_unique, !first_bounded),
                    (first_unique, first_bounded),
                ];
                for (kind, (unique, bounded)) in cases.into_iter().enumerate() {
                    let max = bounded.then_some(min + span);
                    let (val, item_schema, injective) = match kind {
                        0 => (
                            Value::from(domain_seq_schemars::<u16>(
                                min,
                                max,
                                unique,
                                int_schema.clone(),
                            )),
                            int_schema.clone(),
                            true,
                        ),
                        1 => (
                            Value::from(domain_seq_schemars::<String>(
                                min,
                                max,
                                unique,
                                int_schema.clone(),
                            )),
                            int_schema.clone(),
                            true,
                        ),
                        2 => (
                            Value::from(domain_seq_schemars::<bool>(
                                min,
                                max,
                                unique,
                                int_schema.clone(),
                            )),
                            int_schema.clone(),
                            true,
                        ),
                        3 => (
                            Value::from(domain_seq_schemars::<Option<Option<u8>>>(
                                min,
                                max,
                                unique,
                                int_schema.clone(),
                            )),
                            int_schema.clone(),
                            false,
                        ),
                        _ => {
                            let s = JsonSchemaVal::from(flag);
                            (
                                Value::from(domain_seq_schemars::<OpaqueElem>(
                                    min,
                                    max,
                                    unique,
                                    s.clone(),
                                )),
                                s,
                                false,
                            )
                        }
                    };
                    let obj = val.as_object().unwrap();
                    prop_assert_eq!(obj.get("type"), Some(&Value::from("array")));
                    prop_assert_eq!(
                        obj.get("minItems"),
                        Some(&Value::from(u32::try_from(min).unwrap()))
                    );
                    let expected_max = max.map(|m| Value::from(u32::try_from(m).unwrap()));
                    let expected_unique = (unique && injective).then(|| Value::from(true));
                    prop_assert_eq!(obj.get("maxItems"), expected_max.as_ref());
                    prop_assert_eq!(obj.get("uniqueItems"), expected_unique.as_ref());
                    prop_assert_eq!(obj.get("items"), Some(&Value::from(item_schema)));
                }
            }
        }
    }

    mod model_seq_schemars {
        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::Value;

        use super::super::model_seq_schemars;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_bounds_and_item_schema(
                min in 0_usize..=100_usize,
                span in 0_usize..=100_usize,
                flag in any::<bool>(),
            ) {
                let max = min + span;
                let val = Value::from(model_seq_schemars(min, max, JsonSchemaVal::from(flag)));
                let obj = val.as_object().unwrap();
                prop_assert_eq!(obj.get("type"), Some(&Value::from("array")));
                prop_assert_eq!(obj.get("minItems"), Some(&Value::from(u32::try_from(min).unwrap())));
                prop_assert_eq!(obj.get("maxItems"), Some(&Value::from(u32::try_from(max).unwrap())));
                prop_assert_eq!(obj.get("items"), Some(&Value::from(flag)));
            }
        }
    }

    mod model_map_schemars {
        use alloc::string::String;

        use proptest::prelude::*;
        use schemars::Schema as JsonSchemaVal;
        use serde_json::{Map, Value};

        use super::super::{duration_domain_schemars, model_map_schemars, schema_to_schemars};
        use crate::algebra::{CharSet, Schema};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn preserves_bounds_base_map_and_property_names(
                min in 0_usize..=100_usize,
                span in 0_usize..=100_usize,
                flag in any::<bool>(),
                lo in -10_i128..=10_i128,
                int_span in 0_i128..=80_i128,
            ) {
                let empty_defs = Map::new();
                let max = min + span;
                let val = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(true),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                let bounds = val.as_object().unwrap();
                prop_assert_eq!(bounds.get("type"), Some(&Value::from("object")));
                prop_assert_eq!(bounds.get("minProperties"), Some(&Value::from(min)));
                prop_assert_eq!(bounds.get("maxProperties"), Some(&Value::from(max)));
                prop_assert_eq!(bounds.get("additionalProperties"), Some(&Value::from(flag)));
                prop_assert_eq!(bounds.get("propertyNames"), None);

                // Empty key -> `propertyNames: false`.
                let empty_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(false),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&empty_v["propertyNames"], &Value::Bool(false));

                // String key (direct & `$ref`) preserved verbatim.
                let str_key = schema_to_schemars(&Schema::Str {
                    min_chars: 1,
                    max_chars: Some(4),
                    min_bytes: 1,
                    max_bytes: Some(4),
                    charset: CharSet::ASCII_LOWERCASE,
                    opaque: false,
                });
                let str_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &str_key,
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&str_v["propertyNames"], &Value::from(str_key.clone()));

                let mut defs = Map::new();
                defs.insert(String::from("StrKey"), Value::from(str_key.clone()));
                let mut ref_key = Map::new();
                ref_key.insert(String::from("$ref"), Value::from("#/$defs/StrKey"));
                let ref_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(ref_key),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&ref_v["propertyNames"], &Value::from(str_key));

                let mut missing_ref = Map::new();
                missing_ref.insert(String::from("$ref"), Value::from("#/$defs/Missing"));
                let missing_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(missing_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(missing_v.as_object().unwrap().get("propertyNames"), None);
                let mut ext_ref = Map::new();
                ext_ref.insert(String::from("$ref"), Value::from("https://example.com/k"));
                let ext_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(ext_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(ext_v.as_object().unwrap().get("propertyNames"), None);

                // Boolean key -> enum ["true", "false"].
                let mut bool_key = Map::new();
                bool_key.insert(String::from("type"), Value::from("boolean"));
                let bool_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(bool_key),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(
                    &bool_v["propertyNames"]["enum"],
                    &Value::Array(alloc::vec![Value::from("true"), Value::from("false")])
                );

                // Integer key: exact enum for span <= 64, exact decimal-range regex otherwise.
                let hi = lo + int_span;
                let int_key = schema_to_schemars(&Schema::IntInterval { min: lo, max: hi });
                let int_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &int_key,
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                let pn = int_v["propertyNames"].as_object().unwrap();
                prop_assert_eq!(pn.get("type"), Some(&Value::from("string")));
                if int_span <= 64 {
                    let expected_len = usize::try_from(int_span).unwrap() + 1;
                    prop_assert_eq!(pn["enum"].as_array().unwrap().len(), expected_len);
                } else {
                    let pat = pn.get("pattern").and_then(Value::as_str).unwrap();
                    prop_assert!(pat.starts_with('^') && pat.ends_with('$'));
                }

                // Deterministically hit inverted bounds, span==64, exact regex branches, fallbacks, and non-string-keyable types.
                let inv_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &schema_to_schemars(&Schema::IntInterval { min: 5, max: 2 }),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&inv_v["propertyNames"], &Value::Bool(false));

                let edge_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &schema_to_schemars(&Schema::IntInterval { min: 0, max: 64 }),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(edge_v["propertyNames"]["enum"].as_array().unwrap().len(), 65);

                let u8_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &schema_to_schemars(&Schema::IntInterval { min: 0, max: 255 }),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(
                    &u8_v["propertyNames"]["pattern"],
                    &Value::from("^(?:[0-9]|[1-9][0-9]|1[0-9]{2}|2[0-4][0-9]|25[0-5])$")
                );

                let neg_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &schema_to_schemars(&Schema::IntInterval { min: -200, max: -1 }),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(
                    &neg_v["propertyNames"]["pattern"],
                    &Value::from("^-(?:[1-9]|[1-9][0-9]|1[0-9]{2}|200)$")
                );

                let signed_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &schema_to_schemars(&Schema::IntInterval { min: -100, max: 100 }),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(
                    &signed_v["propertyNames"]["pattern"],
                    &Value::from("^(?:-(?:[1-9]|[1-9][0-9]|100)|[0-9]|[1-9][0-9]|100)$")
                );

                let mut min_pos = Map::new();
                min_pos.insert(String::from("type"), Value::from("integer"));
                min_pos.insert(String::from("minimum"), Value::from(1));
                prop_assert_eq!(
                    &Value::from(model_map_schemars(
                        min,
                        max,
                        &JsonSchemaVal::from(min_pos),
                        &empty_defs,
                        JsonSchemaVal::from(flag),
                    ))["propertyNames"]["pattern"],
                    &Value::from("^[1-9][0-9]*$")
                );
                let mut min_only = Map::new();
                min_only.insert(String::from("type"), Value::from("integer"));
                min_only.insert(String::from("minimum"), Value::from(0));
                prop_assert_eq!(
                    &Value::from(model_map_schemars(
                        min,
                        max,
                        &JsonSchemaVal::from(min_only),
                        &empty_defs,
                        JsonSchemaVal::from(flag),
                    ))["propertyNames"]["pattern"],
                    &Value::from("^(0|[1-9][0-9]*)$")
                );
                let mut max_neg = Map::new();
                max_neg.insert(String::from("type"), Value::from("integer"));
                max_neg.insert(String::from("maximum"), Value::from(-1));
                prop_assert_eq!(
                    &Value::from(model_map_schemars(
                        min,
                        max,
                        &JsonSchemaVal::from(max_neg),
                        &empty_defs,
                        JsonSchemaVal::from(flag),
                    ))["propertyNames"]["pattern"],
                    &Value::from("^-[1-9][0-9]*$")
                );
                let mut max_zero = Map::new();
                max_zero.insert(String::from("type"), Value::from("integer"));
                max_zero.insert(String::from("maximum"), Value::from(0));
                prop_assert_eq!(
                    &Value::from(model_map_schemars(
                        min,
                        max,
                        &JsonSchemaVal::from(max_zero),
                        &empty_defs,
                        JsonSchemaVal::from(flag),
                    ))["propertyNames"]["pattern"],
                    &Value::from("^(0|-[1-9][0-9]*)$")
                );
                let mut not_const = Map::new();
                not_const.insert(String::from("type"), Value::from("integer"));
                not_const.insert(String::from("minimum"), Value::from(-128));
                not_const.insert(String::from("maximum"), Value::from(127));
                let mut not_zero = Map::new();
                not_zero.insert(String::from("const"), Value::from(0));
                not_const.insert(String::from("not"), Value::Object(not_zero));
                prop_assert_eq!(
                    &Value::from(model_map_schemars(
                        min,
                        max,
                        &JsonSchemaVal::from(not_const),
                        &empty_defs,
                        JsonSchemaVal::from(flag),
                    ))["propertyNames"]["not"]["const"],
                    &Value::from("0")
                );
                let mut not_enum = Map::new();
                not_enum.insert(String::from("type"), Value::from("integer"));
                let mut not_list = Map::new();
                not_list.insert(
                    String::from("enum"),
                    Value::Array(alloc::vec![Value::from(0), Value::from(2)]),
                );
                not_enum.insert(String::from("not"), Value::Object(not_list));
                prop_assert_eq!(
                    &Value::from(model_map_schemars(
                        min,
                        max,
                        &JsonSchemaVal::from(not_enum),
                        &empty_defs,
                        JsonSchemaVal::from(flag),
                    ))["propertyNames"]["not"]["enum"],
                    &Value::Array(alloc::vec![Value::from("0"), Value::from("2")])
                );
                let mut not_empty = Map::new();
                not_empty.insert(String::from("type"), Value::from("integer"));
                let mut not_empty_list = Map::new();
                not_empty_list.insert(String::from("enum"), Value::Array(alloc::vec![]));
                not_empty.insert(String::from("not"), Value::Object(not_empty_list));
                let not_empty_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(not_empty),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(not_empty_v["propertyNames"].get("not"), None);
                let mut not_other = Map::new();
                not_other.insert(String::from("type"), Value::from("integer"));
                not_other.insert(String::from("not"), Value::Object(Map::new()));
                let not_other_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(not_other),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&not_other_v["propertyNames"], &Value::Bool(false));
                let wide_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &schema_to_schemars(&Schema::IntInterval { min: i128::MIN, max: i128::MAX }),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(wide_v.get("propertyNames"), None);

                for ty in ["object", "array", "null"] {
                    let mut k = Map::new();
                    k.insert(String::from("type"), Value::from(ty));
                    let v = Value::from(model_map_schemars(
                        min,
                        max,
                        &JsonSchemaVal::from(k),
                        &empty_defs,
                        JsonSchemaVal::from(flag),
                    ));
                    prop_assert_eq!(&v["propertyNames"], &Value::Bool(false));
                }
                let dur_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &duration_domain_schemars(),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&dur_v["propertyNames"], &Value::Bool(false));

                let mut obj_branch = Map::new();
                obj_branch.insert(String::from("type"), Value::from("object"));
                let mut one_of_obj = Map::new();
                one_of_obj.insert(
                    String::from("oneOf"),
                    Value::Array(alloc::vec![
                        Value::Object(obj_branch.clone()),
                        Value::Object(obj_branch.clone()),
                    ]),
                );
                let one_of_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(one_of_obj),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&one_of_v["propertyNames"], &Value::Bool(false));
                let mut defs = Map::new();
                defs.insert(String::from("InProgress"), Value::Bool(false));
                let mut annotated_def = Map::new();
                annotated_def.insert(String::from("type"), Value::from("string"));
                annotated_def.insert(String::from("__verin_active_backfill"), Value::Bool(true));
                defs.insert(String::from("AnnotatedStr"), Value::Object(annotated_def));
                defs.insert(String::from("UserAnyKey"), Value::Bool(true));
                defs.insert(String::from("DoneObj"), Value::Object(obj_branch.clone()));
                let mut any_obj_def = Map::new();
                any_obj_def.insert(
                    String::from("anyOf"),
                    Value::Array(alloc::vec![Value::Object(obj_branch)]),
                );
                defs.insert(String::from("AnyObjDef"), Value::Object(any_obj_def));
                let mut cycle_def = Map::new();
                cycle_def.insert(String::from("$ref"), Value::from("#/$defs/SelfCycleRef"));
                defs.insert(String::from("SelfCycleRef"), Value::Object(cycle_def.clone()));
                let mut slash_str = Map::new();
                slash_str.insert(String::from("type"), Value::from("string"));
                defs.insert(String::from("K/K~x%a"), Value::Object(slash_str.clone()));
                defs.insert(String::from("K K"), Value::Object(slash_str.clone()));
                defs.insert(String::from("Trailing~"), Value::Object(slash_str.clone()));
                defs.insert(String::from("Literal~z"), Value::Object(slash_str.clone()));
                defs.insert(String::from("Pct%ZZ"), Value::Object(slash_str.clone()));
                defs.insert(String::from("Pct%2Z"), Value::Object(slash_str.clone()));
                defs.insert(String::from("Trunc%2"), Value::Object(slash_str));
                let mut root_ref = Map::new();
                root_ref.insert(String::from("$ref"), Value::from("#"));
                let root_ref_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(root_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(root_ref_v.as_object().unwrap().get("propertyNames"), None);
                let mut prog_ref = Map::new();
                prog_ref.insert(String::from("$ref"), Value::from("#/$defs/InProgress"));
                let prog_ref_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(prog_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(prog_ref_v.as_object().unwrap().get("propertyNames"), None);
                let mut annotated_ref = Map::new();
                annotated_ref.insert(String::from("$ref"), Value::from("#/$defs/AnnotatedStr"));
                let annotated_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(annotated_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&annotated_v["propertyNames"]["type"], &Value::from("string"));
                for escaped in [
                    "#/$defs/K~1K~0x%25a",
                    "#/$defs/K%20K",
                    "#/$defs/Trailing~",
                    "#/$defs/Literal~z",
                    "#/$defs/Pct%ZZ",
                    "#/$defs/Trunc%2",
                ] {
                    let mut ref_obj = Map::new();
                    ref_obj.insert(String::from("$ref"), Value::from(escaped));
                    let v = Value::from(model_map_schemars(
                        min,
                        max,
                        &JsonSchemaVal::from(ref_obj),
                        &defs,
                        JsonSchemaVal::from(flag),
                    ));
                    prop_assert_eq!(&v["propertyNames"]["type"], &Value::from("string"));
                }
                // Sibling `maxLength` beside a chained `$ref` is preserved in `propertyNames`.
                let mut p_defs = defs.clone();
                let mut p_word = Map::new();
                p_word.insert(String::from("type"), Value::from("string"));
                p_word.insert(String::from("minLength"), Value::from(1));
                p_word.insert(String::from("maxLength"), Value::from(4));
                p_defs.insert(String::from("PWord"), Value::Object(p_word));
                let mut p_alias = Map::new();
                p_alias.insert(String::from("$ref"), Value::from("#/$defs/PWord"));
                p_defs.insert(String::from("PAlias"), Value::Object(p_alias));
                let mut p_sib = Map::new();
                p_sib.insert(String::from("$ref"), Value::from("#/$defs/PAlias"));
                p_sib.insert(String::from("maxLength"), Value::from(2));
                let p_sib_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(p_sib),
                    &p_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&p_sib_v["propertyNames"]["maxLength"], &Value::from(2));
                let mut bad_utf8_ref = Map::new();
                bad_utf8_ref.insert(String::from("$ref"), Value::from("#/$defs/%FF"));
                let bad_utf8_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(bad_utf8_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(bad_utf8_v.as_object().unwrap().get("propertyNames"), None);
                let mut int_not_sibling = Map::new();
                int_not_sibling.insert(String::from("type"), Value::from("integer"));
                int_not_sibling.insert(String::from("minimum"), Value::from(1));
                int_not_sibling.insert(String::from("maximum"), Value::from(255));
                let mut not_with_max = Map::new();
                not_with_max.insert(String::from("const"), Value::from(1));
                not_with_max.insert(String::from("maximum"), Value::from(0));
                int_not_sibling.insert(String::from("not"), Value::Object(not_with_max));
                let sibling_pn = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(int_not_sibling),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(sibling_pn.get("propertyNames"), None);
                let mut int_not_non_int = Map::new();
                int_not_non_int.insert(String::from("type"), Value::from("integer"));
                int_not_non_int.insert(String::from("minimum"), Value::from(1));
                int_not_non_int.insert(String::from("maximum"), Value::from(255));
                let mut not_str_enum = Map::new();
                not_str_enum
                    .insert(String::from("enum"), Value::Array(alloc::vec![Value::from("x")]));
                int_not_non_int.insert(String::from("not"), Value::Object(not_str_enum));
                let non_int_pn = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(int_not_non_int),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(non_int_pn["propertyNames"].get("not"), None);

                let mut not_min = Map::new();
                not_min.insert(String::from("minimum"), Value::from(5));
                let mut int_not_min = Map::new();
                int_not_min.insert(String::from("type"), Value::from("integer"));
                int_not_min.insert(String::from("not"), Value::Object(not_min));
                assert_eq!(
                    Value::from(model_map_schemars(
                        0,
                        2,
                        &JsonSchemaVal::from(int_not_min),
                        &empty_defs,
                        JsonSchemaVal::from(true),
                    ))
                    .get("propertyNames"),
                    None
                );

            let mut user_any_ref = Map::new();
                user_any_ref.insert(String::from("$ref"), Value::from("#/$defs/UserAnyKey"));
                let user_any_ref_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(user_any_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(user_any_ref_v.as_object().unwrap().get("propertyNames"), None);
                let mut done_ref = Map::new();
                done_ref.insert(String::from("$ref"), Value::from("#/$defs/DoneObj"));
                let done_ref_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(done_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&done_ref_v["propertyNames"], &Value::Bool(false));
                let mut any_def_ref = Map::new();
                any_def_ref.insert(String::from("$ref"), Value::from("#/$defs/AnyObjDef"));
                let any_def_ref_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(any_def_ref),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&any_def_ref_v["propertyNames"], &Value::Bool(false));
                let cycle_def_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(cycle_def),
                    &defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(cycle_def_v.as_object().unwrap().get("propertyNames"), None);

                let mut nested_any = Map::new();
                nested_any.insert(
                    String::from("anyOf"),
                    Value::Array(alloc::vec![Value::from(duration_domain_schemars()), Value::Bool(true)]),
                );
                let nested_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(nested_any),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(nested_v.as_object().unwrap().get("propertyNames"), None);
                let mut any_non_obj = Map::new();
                any_non_obj.insert(
                    String::from("anyOf"),
                    Value::Array(alloc::vec![Value::Object(Map::new())]),
                );
                let any_non_obj_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(any_non_obj),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(any_non_obj_v.as_object().unwrap().get("propertyNames"), None);
                let mut empty_any = Map::new();
                empty_any.insert(String::from("anyOf"), Value::Array(alloc::vec![]));
                let empty_any_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(empty_any.clone()),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(empty_any_v.as_object().unwrap().get("propertyNames"), None);
                let mut nested_empty_any = Map::new();
                nested_empty_any.insert(
                    String::from("anyOf"),
                    Value::Array(alloc::vec![Value::Object(empty_any)]),
                );
                let nested_empty_any_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(nested_empty_any),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(
                    nested_empty_any_v.as_object().unwrap().get("propertyNames"),
                    None
                );
                let mut num_key = Map::new();
                num_key.insert(String::from("type"), Value::from("number"));
                let num_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(num_key),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(num_v.as_object().unwrap().get("propertyNames"), None);
                let untyped_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::from(Map::new()),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(untyped_v.as_object().unwrap().get("propertyNames"), None);

                // S15-3..S15-9 proptest coverage: distinct `$id` cycle keys, branch `$id`
                // isolation, orphan `$ref` scope preservation, conditional `if`/`then`/`else`
                // isolation, non-string `minLength`/`maxLength`, and `integer` ∩ `number`.
                let mut two_res_defs = Map::new();
                two_res_defs.insert(
                    String::from("Letter"),
                    serde_json::json!({
                        "$id": "https://example.test/other.json",
                        "$defs": {"Letter": {"type": "string", "pattern": "^[A-Z]$"}},
                        "$ref": "#/$defs/Letter"
                    }),
                );
                let two_res_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({"$ref": "#/$defs/Letter"})).unwrap(),
                    &two_res_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&two_res_v["propertyNames"]["pattern"], &Value::from("^[A-Z]$"));

                let mut outer_defs = Map::new();
                outer_defs.insert(String::from("Shared"), serde_json::json!({"type": "object"}));
                let local_any_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({
                        "$id": "https://example.test/local.json",
                        "$defs": {"Shared": {"type": "string"}},
                        "anyOf": [{"$ref": "#/$defs/Shared"}]
                    }))
                    .unwrap(),
                    &outer_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(local_any_v.as_object().unwrap().get("propertyNames"), None);

                let orphan_sib_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({
                        "$id": "https://example.test/sib.json",
                        "$defs": {
                            "Word": {"type": "string"},
                            "Text": {"type": "string", "minLength": 1}
                        },
                        "allOf": [{"$ref": "#/$defs/Text"}],
                        "$ref": "#/$defs/Word"
                    }))
                    .unwrap(),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(
                    &orphan_sib_v["propertyNames"]["allOf"][0]["$id"],
                    &Value::from("https://example.test/sib.json?verin_res=0")
                );
                let nested_res_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({
                        "$id": "https://example.test/outer.json",
                        "$defs": {
                            "Word": {
                                "$id": "https://example.test/inner.json?q=1#h",
                                "$defs": {"Forbidden": {"const": "bad"}},
                                "type": "string",
                                "pattern": "^[a-z]+$",
                                "not": {"$ref": "#/$defs/Forbidden"}
                            }
                        },
                        "pattern": "^[a-z]{1,4}$",
                        "not": {"const": "zz"},
                        "$ref": "#/$defs/Word"
                    }))
                    .unwrap(),
                    &empty_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert!(nested_res_v["propertyNames"].get("$id").is_none());
                prop_assert_eq!(
                    &nested_res_v["propertyNames"]["allOf"][0]["$id"],
                    &Value::from("https://example.test/inner.json?q=1&verin_res=0")
                );
                prop_assert!(nested_res_v["propertyNames"]["allOf"][1].get("$id").is_none());

                let mut delayed_defs = Map::new();
                delayed_defs.insert(String::from("BaseUntyped"), serde_json::json!({}));
                delayed_defs.insert(
                    String::from("MidC"),
                    serde_json::json!({"$ref": "#/$defs/BaseUntyped", "minLength": 2, "maxLength": 4}),
                );
                let delayed_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({"$ref": "#/$defs/MidC", "type": "string"})).unwrap(),
                    &delayed_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&delayed_v["propertyNames"]["minLength"], &Value::from(2));
                prop_assert_eq!(&delayed_v["propertyNames"]["maxLength"], &Value::from(4));

                let mut int_sib_defs = Map::new();
                int_sib_defs.insert(
                    String::from("IntBase"),
                    serde_json::json!({"type": "integer", "minimum": -10, "maximum": 10}),
                );
                let int_sib_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({"$ref": "#/$defs/IntBase", "not": {"const": 0}})).unwrap(),
                    &int_sib_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&int_sib_v["propertyNames"]["not"]["const"], &Value::from("0"));
                int_sib_defs.insert(
                    String::from("IntWithNot"),
                    serde_json::json!({"type": "integer", "minimum": -10, "maximum": 10, "not": {"const": 1}}),
                );
                let int_both_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({"$ref": "#/$defs/IntWithNot", "not": {"const": 2}})).unwrap(),
                    &int_sib_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(
                    &int_both_v["propertyNames"]["not"]["enum"],
                    &serde_json::json!(["1", "2"])
                );

                let mut cond_defs = Map::new();
                cond_defs.insert(
                    String::from("BaseIf"),
                    serde_json::json!({"type": "string", "enum": ["A", "B"], "if": {"const": "A"}}),
                );
                let cond_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({
                        "$ref": "#/$defs/BaseIf",
                        "then": {"const": "B"}
                    }))
                    .unwrap(),
                    &cond_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert!(cond_v["propertyNames"].get("then").is_none());
                prop_assert_eq!(&cond_v["propertyNames"]["allOf"][0]["then"]["const"], &Value::from("B"));

                let mut num_defs = Map::new();
                num_defs.insert(
                    String::from("SmallInt"),
                    serde_json::json!({"type": "integer", "minimum": 1, "maximum": 3}),
                );
                let num_overlap_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({
                        "$ref": "#/$defs/SmallInt",
                        "type": ["number", "boolean"],
                        "minLength": 2,
                        "maxLength": 1
                    }))
                    .unwrap(),
                    &num_defs,
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(
                    &num_overlap_v["propertyNames"]["enum"],
                    &serde_json::json!(["1", "2", "3"])
                );
                let union_lit_false_v = Value::from(model_map_schemars(
                    min,
                    max,
                    &JsonSchemaVal::try_from(serde_json::json!({
                        "$ref": "#/$defs/UnionLit"
                    }))
                    .unwrap(),
                    &{
                        let mut d = Map::new();
                        d.insert(
                            String::from("UnionLit"),
                            serde_json::json!({"anyOf": [{"type": "array"}, false]}),
                        );
                        d
                    },
                    JsonSchemaVal::from(flag),
                ));
                prop_assert_eq!(&union_lit_false_v["propertyNames"], &Value::Bool(false));
            }
        }
    }

    mod float_domain_schemars {
        use proptest::prelude::*;
        use serde_json::Value;

        use super::super::float_domain_schemars;
        use crate::algebra::Schema;

        #[test]
        fn admits_both_wire_and_widened_values_in_single_point_windows() {
            use proptest::test_runner::{Config, TestRunner};
            TestRunner::new(Config {
                cases: 256,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(0x3f00_0000_u32..0x4000_0000), |bits| {
                let x = f32::from_bits(bits);
                let y = f64::from(x);
                let raw = Schema::FloatInterval {
                    min: f64::from(x.next_down()).next_up(),
                    max: f64::from(x.next_up()).next_down(),
                };
                let point = Schema::Float32Interval { min: x, max: x };
                let schema = crate::schema_to_schemars(&point);
                assert_eq!(float_domain_schemars::<f32>(&raw), schema);
                let gap = Schema::FloatInterval {
                    min: y.next_up(),
                    max: f64::from(x.next_up()).next_down(),
                };
                let gap = Value::from(float_domain_schemars::<f32>(&gap));
                assert!(gap["minimum"].as_f64().unwrap() > gap["maximum"].as_f64().unwrap());
                let json = Value::from(schema);
                let wire =
                    serde_json::from_str::<f64>(&serde_json::to_string(&x).unwrap()).unwrap();
                let bounds = json["minimum"].as_f64().unwrap()..=json["maximum"].as_f64().unwrap();
                for value in [y, wire] {
                    assert!(bounds.contains(&value));
                }
                assert!(!bounds.contains(&f64::from(x.next_down())));
                assert!(!bounds.contains(&f64::from(x.next_up())));
                Ok(())
            })
            .unwrap();
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn f32_schema_always_admits_both_exact_and_serialized_endpoints(
                a in <f32 as crate::boundary::testing::FloatSample>::finite_strategy(),
                b in <f32 as crate::boundary::testing::FloatSample>::finite_strategy(),
            ) {
                let (lo_f32, hi_f32) = if a <= b { (a, b) } else { (b, a) };
                let schema =
                    Schema::FloatInterval { min: f64::from(lo_f32), max: f64::from(hi_f32) };
                let js = Value::from(float_domain_schemars::<f32>(&schema));
                let obj = js.as_object().unwrap();
                let min_bound = obj.get("minimum").and_then(Value::as_f64).unwrap();
                let max_bound = obj.get("maximum").and_then(Value::as_f64).unwrap();
                let lo_wire: f64 = serde_json::to_string(&lo_f32).unwrap().parse().unwrap();
                let hi_wire: f64 = serde_json::to_string(&hi_f32).unwrap().parse().unwrap();
                prop_assert!(min_bound <= f64::from(lo_f32) && min_bound <= lo_wire);
                prop_assert!(max_bound >= f64::from(hi_f32) && max_bound >= hi_wire);

                prop_assert_eq!(
                    Value::from(float_domain_schemars::<f32>(&Schema::Opaque)),
                    Value::from(true)
                );
                let f64_js = Value::from(float_domain_schemars::<f64>(&schema));
                prop_assert_eq!(
                    f64_js.as_object().unwrap().get("minimum").and_then(Value::as_f64),
                    Some(f64::from(lo_f32))
                );
            }
        }
    }

    mod type_schema_id {
        use alloc::borrow::Cow;

        use proptest::prelude::*;

        use super::super::type_schema_id;

        #[test]
        fn distinct_types_always_yield_distinct_ids() {
            type Build = fn() -> Cow<'static, str>;

            let types: [(&str, Build); 5] = [
                ("u8", type_schema_id::<u8>),
                ("u16", type_schema_id::<u16>),
                ("[u8; 2]", type_schema_id::<[u8; 2]>),
                ("core::option::Option<u8>", type_schema_id::<Option<u8>>),
                ("core::option::Option<u16>", type_schema_id::<Option<u16>>),
            ];
            proptest::test_runner::TestRunner::new(proptest::test_runner::Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })
            .run(&(0..types.len(), 1..types.len()), |(first, offset)| {
                let second = (first + offset) % types.len();
                let (name, build) = types[first];
                let id = build();
                prop_assert_ne!(&id, &types[second].1());
                prop_assert_eq!(id.split_once('#').unwrap().0, name);
                Ok(())
            })
            .unwrap();
        }
    }

    mod str_normalized {
        use proptest::prelude::*;
        use serde_json::Value;

        use super::super::{
            SchemarsGenerator, StrSchemaCase, StrSchemaTrim, str_normalized_schemars,
        };
        use crate::algebra::{CharSet, Schema};

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 64,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn normalized_deserialize_bounds_cover_all_trimmed_lengths(
                min_c in 0_usize..=4,
                span in 0_usize..=8,
                use_ascii_trim in any::<bool>(),
            ) {
                let max_c = min_c + span;
                let trim = if use_ascii_trim {
                    StrSchemaTrim::Ascii
                } else {
                    StrSchemaTrim::Unicode
                };
                let schema = Schema::Str {
                    min_chars: min_c,
                    max_chars: Some(max_c),
                    min_bytes: 0,
                    max_bytes: None,
                    charset: CharSet::ASCII_LOWERCASE,
                    opaque: false,
                };
                let val = Value::from(str_normalized_schemars(
                    &schema,
                    &[],
                    &[(min_c, max_c)],
                    &[],
                    Some(trim),
                    Some(StrSchemaCase::Lower),
                    &SchemarsGenerator::default(),
                ));
                prop_assert_eq!(val["minLength"].as_u64(), Some(min_c as u64));
                prop_assert_eq!(val["maxLength"].as_u64(), Some((max_c + 64) as u64));
                let pat = val["pattern"].as_str().unwrap();
                prop_assert!(pat.contains("[A-Za-z]+"));
            }

            #[cfg(feature = "serde")]
            #[test]
            fn trim_deserialize_max_length_agrees_with_serde_str_len_cap(
                byte_ranges in proptest::collection::vec((0_usize..=16, 0_usize..=16), 0..=3),
                char_ranges in proptest::collection::vec((0_usize..=16, 0_usize..=16), 0..=3),
                pair in proptest::option::of((0_usize..=16, 0_usize..=16)),
            ) {
                use crate::boundary::serde::{StrCap, StrLenCap};

                let mut cap = StrLenCap::Uncapped;
                for &(lo, hi) in &byte_ranges {
                    cap = cap.intersect(StrLenCap::BytesRange { min: lo, max: hi });
                }
                for &(lo, hi) in &char_ranges {
                    cap = cap.intersect(StrLenCap::CharsRange { min: lo, max: hi });
                }
                let discrete: alloc::vec::Vec<usize> = match pair {
                    Some((a, b)) => {
                        cap = cap.intersect(StrLenCap::bytes_pair(a, b));
                        alloc::vec![a, b]
                    }
                    None => alloc::vec![],
                };
                let expected = match cap.into_str_cap() {
                    StrCap::Uncapped => None,
                    StrCap::Bytes(n) | StrCap::Chars(n) => Some((n + 64) as u64),
                };
                let schema = Schema::Str {
                    min_chars: 0,
                    max_chars: None,
                    min_bytes: 0,
                    max_bytes: None,
                    charset: CharSet::ANY,
                    opaque: false,
                };
                let val = Value::from(str_normalized_schemars(
                    &schema,
                    &byte_ranges,
                    &char_ranges,
                    &discrete,
                    Some(StrSchemaTrim::Unicode),
                    None,
                    &SchemarsGenerator::default(),
                ));
                prop_assert_eq!(val.get("maxLength").and_then(Value::as_u64), expected);
            }
        }
    }

    mod total_map {
        use schemars::JsonSchema;
        use serde_json::{Value, json};

        use super::super::SchemarsGenerator;
        use crate::kernel::Value as VerinValue;
        use crate::primitive::{ClosedSet, TotalMap};

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Tier {
            Economy,
            Business,
        }

        impl crate::kernel::ValueSeal for Tier {}
        impl VerinValue for Tier {}

        impl ClosedSet for Tier {
            const COUNT: usize = 2;

            fn index(self) -> usize {
                match self {
                    Self::Economy => 0,
                    Self::Business => 1,
                }
            }

            fn as_str(self) -> &'static str {
                match self {
                    Self::Economy => "economy",
                    Self::Business => "business",
                }
            }

            fn members() -> &'static [Self] {
                &[Self::Economy, Self::Business]
            }
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum EmptyKey {}

        impl crate::kernel::ValueSeal for EmptyKey {}
        impl VerinValue for EmptyKey {}

        impl ClosedSet for EmptyKey {
            const COUNT: usize = 0;

            fn index(self) -> usize {
                match self {}
            }

            fn as_str(self) -> &'static str {
                match self {}
            }

            fn members() -> &'static [Self] {
                &[]
            }
        }

        #[test]
        fn emits_strict_closed_object_schema_in_member_order() {
            assert_eq!(Tier::Economy.index(), 0);
            assert_eq!(Tier::Business.index(), 1);
            assert!(TotalMap::<Tier, u32>::inline_schema());
            assert!(TotalMap::<Tier, u32>::schema_name().contains("Tier"));
            assert!(TotalMap::<Tier, u32>::schema_id().contains("verin::TotalMap<"));

            let mut generator = SchemarsGenerator::default();
            let val = Value::from(generator.subschema_for::<TotalMap<Tier, u32>>());
            assert_eq!(val["type"], json!("object"));
            assert_eq!(val["required"], json!(["economy", "business"]));
            assert_eq!(val["additionalProperties"], json!(false));
            assert_eq!(val["properties"]["economy"]["type"], json!("integer"));
            assert_eq!(val["properties"]["business"]["type"], json!("integer"));

            let empty = Value::from(generator.subschema_for::<TotalMap<EmptyKey, u32>>());
            assert_eq!(empty["type"], json!("object"));
            assert_eq!(empty["properties"], json!({}));
            assert_eq!(empty["required"], json!([]));
            assert_eq!(empty["additionalProperties"], json!(false));
        }
    }
}

//! General [`serde::Deserializer`] adapter that carries an enclosing
//! [`FieldLabel`] through arbitrary container nesting and third-party
//! [`serde::Deserialize`] types without polymorphic recursion or altering
//! native Serde syntax, EOF, or I/O error categories.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::type_name;
use core::fmt::{self, Debug, Display, Formatter, Write as _};
use core::marker::PhantomData;

use serde::de::value::Error as Native;
use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, EnumAccess, Expected, MapAccess, SeqAccess,
    Unexpected, VariantAccess, Visitor,
};

use crate::boundary::field_label::{
    FieldLabel, is_display_transparent, render_labeled_err, strip_error_decoration,
};

const ERASED_PROBE_TAG: &str = "\0__verin_erased_tag__";

/// Private zero-sized probe passed through [`de::Error::custom`] so nested
/// labeled deserializers detect [`ErasedError`] without reserving any field
/// name or using global mutable state.
struct ErasedProbe;

impl Display for ErasedProbe {
    fn fmt(&self, _f: &mut Formatter<'_>) -> fmt::Result {
        Ok(())
    }
}

struct PrefixBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
    overflowed: bool,
}

impl<const N: usize> PrefixBuf<N> {
    const fn new() -> Self {
        Self { buf: [0; N], len: 0, overflowed: false }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

impl<const N: usize> fmt::Write for PrefixBuf<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let avail = N - self.len;
        let bytes = s.as_bytes();
        if bytes.len() > avail {
            self.buf[self.len..].copy_from_slice(&bytes[..avail]);
            self.len = N;
            self.overflowed = true;
            return Err(fmt::Error);
        }
        self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        Ok(())
    }
}

// `serde::Deserializer<'de>` places no `'static` bound on `D` or `D::Error`,
// so `core::any::Any` downcasting is unavailable under `#![no_std]` and
// `#![forbid(unsafe_code)]`. Flattening nested `deserialize_with_label` calls
// therefore identifies `ErasedError` via `type_name::<E>()` confirmed by
// `E::custom(ErasedProbe)`, and distinguishes `ErasedError::Custom` from
// `Stored`/`Native` by its derived `Debug` prefix `"Custom("`.
fn has_erased_probe(err: &impl Display) -> bool {
    let mut buf = PrefixBuf::<24>::new();
    let _ = write!(buf, "{err}");
    !buf.overflowed && buf.as_bytes() == ERASED_PROBE_TAG.as_bytes()
}

fn is_custom_erased(err: &impl Debug) -> bool {
    let mut buf = PrefixBuf::<8>::new();
    let _ = write!(buf, "{err:?}");
    buf.as_bytes().starts_with(b"Custom(")
}

fn make_custom_erased(type_id: &'static str, msg: &dyn Display) -> ErasedError {
    if type_id == type_name::<ErasedProbe>() {
        ErasedError::Internal(ERASED_PROBE_TAG)
    } else {
        ErasedError::Custom(CustomError::new(CustomKind::Message(format!("{msg}"))))
    }
}

fn probe_erased<E: de::Error>() -> bool {
    has_erased_probe(&E::custom(ErasedProbe))
}

fn is_erased_error_by_name(name: &'static str, probe: fn() -> bool) -> bool {
    name == type_name::<ErasedError>() && probe()
}

fn is_labeled_deserializer_by_name(
    de_name: &'static str,
    err_name: &'static str,
    probe: fn() -> bool,
) -> bool {
    de_name == type_name::<LabeledDeserializer<'static, 'static>>()
        && is_erased_error_by_name(err_name, probe)
}

#[inline]
fn is_labeled_deserializer<'de, D: Deserializer<'de>>() -> bool {
    is_labeled_deserializer_by_name(
        type_name::<D>(),
        type_name::<D::Error>(),
        probe_erased::<D::Error>,
    )
}

#[inline]
fn select_by_bool<T>(flag: bool, on_true: T, on_false: T) -> T {
    if flag { on_true } else { on_false }
}

#[derive(Clone, Copy)]
enum LabelDispatch {
    /// Directly nested over [`LabeledDeserializer`]: prepends prefixes in place
    /// onto [`ErasedError`] without eager formatting, preserving all seven
    /// structured Serde error kinds at arbitrary nesting depth.
    DirectLabeled,
    /// Third-party wrapper deserializer carrying [`ErasedError`] (such as
    /// Serde's `#[serde(flatten)]` `FlatMapDeserializer`) that cannot accept
    /// our private `deserialize_newtype_struct` hook: falls back to formatting
    /// custom errors through `Display` (`Native`) while keeping `Stored` errors
    /// untouched.
    FlatErased,
    /// Outermost concrete [`Deserializer`]: wraps once in [`LabeledDeserializer`].
    Wrapped,
}

fn classify_label_dispatch(
    de_name: &'static str,
    err_name: &'static str,
    probe: fn() -> bool,
) -> LabelDispatch {
    if is_labeled_deserializer_by_name(de_name, err_name, probe) {
        LabelDispatch::DirectLabeled
    } else if is_erased_error_by_name(err_name, probe) {
        LabelDispatch::FlatErased
    } else {
        LabelDispatch::Wrapped
    }
}

#[inline]
fn select_label_dispatch<T>(kind: LabelDispatch, direct: T, flat: T, wrapped: T) -> T {
    match kind {
        LabelDispatch::DirectLabeled => direct,
        LabelDispatch::FlatErased => flat,
        LabelDispatch::Wrapped => wrapped,
    }
}

struct VisitorExpecting<'a, V>(&'a V);

impl<'de, V: Visitor<'de>> Display for VisitorExpecting<'_, V> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.expecting(f)
    }
}

struct NestedLabelVisitor<'a, S> {
    seed: S,
    label: FieldLabel<'a>,
}

impl<'de, S: DeserializeSeed<'de>> Visitor<'de> for NestedLabelVisitor<'_, S> {
    type Value = S::Value;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.label, f)
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        self.seed.deserialize(deserializer)
    }
}

struct NestedStructuralVisitor<'a, S> {
    seed: S,
    label: FieldLabel<'a>,
}

impl<'de, S: DeserializeSeed<'de>> Visitor<'de> for NestedStructuralVisitor<'_, S> {
    type Value = S::Value;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.label, f)
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        self.seed.deserialize(deserializer)
    }
}

struct CapturedKeySeed;

impl<'de> DeserializeSeed<'de> for CapturedKeySeed {
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Option<String>, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl Visitor<'_> for CapturedKeySeed {
    type Value = Option<String>;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("a captured key")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Option<String>, E> {
        Ok(Some(String::from(v)))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Option<String>, E> {
        Ok(None)
    }
}

struct NestedKeyCaptureVisitor<'a, S> {
    seed: S,
    captured: &'a mut Option<String>,
}

impl<'de, S: DeserializeSeed<'de>> Visitor<'de> for NestedKeyCaptureVisitor<'_, S> {
    type Value = S::Value;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("a map key")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        match map.next_entry_seed(self.seed, CapturedKeySeed)? {
            Some((value, captured)) => {
                *self.captured = captured;
                Ok(value)
            }
            None => Err(de::Error::custom("key capture deserializer did not run")),
        }
    }
}

struct KeyCaptureMap<'a, 'de> {
    inner: Option<&'a mut dyn ErasedDe<'de>>,
    captured: Option<String>,
}

impl<'de> MapAccess<'de> for KeyCaptureMap<'_, 'de> {
    type Error = ErasedError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, ErasedError> {
        match self.inner.take() {
            Some(inner) => seed
                .deserialize(LabeledDeserializer { inner, key_out: Some(&mut self.captured) })
                .map(Some),
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, ErasedError> {
        match self.captured.take() {
            Some(key) => seed.deserialize(serde::de::value::StringDeserializer::new(key)),
            None => seed.deserialize(serde::de::value::UnitDeserializer::new()),
        }
    }
}

fn generic_type_prefix(sample: &'static str) -> &'static str {
    sample.strip_suffix("()>").unwrap_or(sample)
}

#[derive(Clone, Copy)]
enum NewtypeKind {
    NestedLabel,
    NestedStructural,
    NestedKeyCapture,
    Normal,
}

fn classify_newtype_visitor(visitor_name: &'static str) -> NewtypeKind {
    if visitor_name.starts_with(generic_type_prefix(type_name::<NestedLabelVisitor<'static, ()>>()))
    {
        NewtypeKind::NestedLabel
    } else if visitor_name
        .starts_with(generic_type_prefix(type_name::<NestedStructuralVisitor<'static, ()>>()))
    {
        NewtypeKind::NestedStructural
    } else if visitor_name
        .starts_with(generic_type_prefix(type_name::<NestedKeyCaptureVisitor<'static, ()>>()))
    {
        NewtypeKind::NestedKeyCapture
    } else {
        NewtypeKind::Normal
    }
}

#[inline]
fn select_newtype_kind<T>(
    kind: NewtypeKind,
    label: T,
    structural: T,
    key_capture: T,
    normal: T,
) -> T {
    match kind {
        NewtypeKind::NestedLabel => label,
        NewtypeKind::NestedStructural => structural,
        NewtypeKind::NestedKeyCapture => key_capture,
        NewtypeKind::Normal => normal,
    }
}

fn run_newtype_nested_label<'de, V: Visitor<'de>>(
    de: LabeledDeserializer<'_, 'de>,
    _name: &'static str,
    visitor: V,
) -> Result<V::Value, ErasedError> {
    let prefix = format!("{}", VisitorExpecting(&visitor));
    visitor.visit_newtype_struct(de).map_err(|err| err.prepend_prefix(&prefix))
}

fn run_newtype_nested_structural<'de, V: Visitor<'de>>(
    de: LabeledDeserializer<'_, 'de>,
    _name: &'static str,
    visitor: V,
) -> Result<V::Value, ErasedError> {
    let prefix = format!("{}", VisitorExpecting(&visitor));
    visitor.visit_newtype_struct(de).map_err(|err| err.prepend_structural_prefix(&prefix))
}

fn run_newtype_nested_key_capture<'de, V: Visitor<'de>>(
    de: LabeledDeserializer<'_, 'de>,
    _name: &'static str,
    visitor: V,
) -> Result<V::Value, ErasedError> {
    let LabeledDeserializer { inner, key_out: _ } = de;
    visitor.visit_map(KeyCaptureMap { inner: Some(inner), captured: None })
}

fn run_newtype_normal<'de, V: Visitor<'de>>(
    de: LabeledDeserializer<'_, 'de>,
    name: &'static str,
    visitor: V,
) -> Result<V::Value, ErasedError> {
    de.run(DeReq::NewtypeStruct(name), visitor)
}

fn run_direct_labeled<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
    label: FieldLabel<'_>,
) -> Result<T, D::Error> {
    deserializer
        .deserialize_newtype_struct("", NestedLabelVisitor { seed: PhantomData::<T>, label })
}

fn run_flat_erased<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
    label: FieldLabel<'_>,
) -> Result<T, D::Error> {
    T::deserialize(deserializer)
        .map_err(|err| if is_custom_erased(&err) { label.format_err(err) } else { err })
}

fn run_wrapped<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
    label: FieldLabel<'_>,
) -> Result<T, D::Error> {
    let mut slot = DeSlot { de: Some(deserializer), errs: Vec::new() };
    let res = T::deserialize(LabeledDeserializer { inner: &mut slot, key_out: None });
    slot.finish_result(res, label)
}

/// Deserialize `T` while carrying `label` into any nested Verin validation,
/// ingress-cap, or model field error at arbitrary container depth.
///
/// Only the outermost labeled boundary wraps the underlying [`Deserializer`] in
/// a [`LabeledDeserializer`]; directly nested labeled calls over a
/// [`LabeledDeserializer`] prepend their label directly onto [`ErasedError`]
/// without eager formatting or extra adapter frames, keeping stack depth,
/// forwarding work, and all seven structured Serde error kinds intact. Third-
/// party wrapper deserializers carrying [`ErasedError`] (such as
/// `#[serde(flatten)]`) deserialize flat via [`LabelDispatch::FlatErased`].
#[inline]
pub(crate) fn deserialize_with_label<'de, T, D>(
    deserializer: D,
    label: FieldLabel<'_>,
) -> Result<T, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    match label {
        FieldLabel::None => T::deserialize(deserializer),
        FieldLabel::Single(_)
        | FieldLabel::Nested(_, _)
        | FieldLabel::Index(_, _)
        | FieldLabel::Key(_, _) => {
            let run: fn(D, FieldLabel<'_>) -> Result<T, D::Error> = select_label_dispatch(
                classify_label_dispatch(
                    type_name::<D>(),
                    type_name::<D::Error>(),
                    probe_erased::<D::Error>,
                ),
                run_direct_labeled::<T, D>,
                run_flat_erased::<T, D>,
                run_wrapped::<T, D>,
            );
            run(deserializer, label)
        }
    }
}

fn run_key_capture_direct<'de, S: DeserializeSeed<'de>, D: Deserializer<'de>>(
    deserializer: D,
    seed: S,
    captured: &mut Option<String>,
) -> Result<S::Value, D::Error> {
    deserializer.deserialize_newtype_struct("", NestedKeyCaptureVisitor { seed, captured })
}

fn run_key_capture_wrapped<'de, S: DeserializeSeed<'de>, D: Deserializer<'de>>(
    deserializer: D,
    seed: S,
    captured: &mut Option<String>,
) -> Result<S::Value, D::Error> {
    let mut slot = DeSlot { de: Some(deserializer), errs: Vec::new() };
    let res = seed.deserialize(LabeledDeserializer { inner: &mut slot, key_out: Some(captured) });
    slot.finish_result(res, FieldLabel::None)
}

type KeyCaptureFn<'de, S, D> =
    fn(
        D,
        S,
        &mut Option<String>,
    ) -> Result<<S as DeserializeSeed<'de>>::Value, <D as Deserializer<'de>>::Error>;

/// Deserialize a map key with `seed` while capturing any top-level scalar or
/// newtype-wrapped scalar wire representation into `captured` without adding
/// polymorphic recursion.
#[inline]
pub(crate) fn deserialize_seed_capturing_key<'de, S, D>(
    deserializer: D,
    seed: S,
    captured: &mut Option<String>,
) -> Result<S::Value, D::Error>
where
    S: DeserializeSeed<'de>,
    D: Deserializer<'de>,
{
    let run: KeyCaptureFn<'de, S, D> = select_by_bool(
        is_labeled_deserializer::<D>(),
        run_key_capture_direct::<S, D>,
        run_key_capture_wrapped::<S, D>,
    );
    run(deserializer, seed, captured)
}

fn run_structural_direct<'de, S: DeserializeSeed<'de>, D: Deserializer<'de>>(
    deserializer: D,
    seed: S,
    label: FieldLabel<'_>,
) -> Result<S::Value, D::Error> {
    deserializer.deserialize_newtype_struct("", NestedStructuralVisitor { seed, label })
}

fn run_structural_concrete<'de, S: DeserializeSeed<'de>, D: Deserializer<'de>>(
    deserializer: D,
    seed: S,
    label: FieldLabel<'_>,
) -> Result<S::Value, D::Error> {
    crate::boundary::serde::prefix_structural_err(seed.deserialize(deserializer), label)
}

type StructuralPrefixFn<'de, S, D> =
    fn(
        D,
        S,
        FieldLabel<'_>,
    ) -> Result<<S as DeserializeSeed<'de>>::Value, <D as Deserializer<'de>>::Error>;

/// Deserialize `seed` while prefixing any unprefixed structural carrier error
/// with `label`. When running directly inside an outer [`LabeledDeserializer`],
/// defers formatting by prepending `label` onto structured [`ErasedError`]s in
/// place instead of eagerly formatting through `Native`.
#[inline]
pub(crate) fn deserialize_seed_prefixing_structural<'de, S, D>(
    deserializer: D,
    seed: S,
    label: FieldLabel<'_>,
) -> Result<S::Value, D::Error>
where
    S: DeserializeSeed<'de>,
    D: Deserializer<'de>,
{
    match label {
        FieldLabel::None => seed.deserialize(deserializer),
        FieldLabel::Single(_)
        | FieldLabel::Nested(_, _)
        | FieldLabel::Index(_, _)
        | FieldLabel::Key(_, _) => {
            let run: StructuralPrefixFn<'de, S, D> = select_by_bool(
                is_labeled_deserializer::<D>(),
                run_structural_direct::<S, D>,
                run_structural_concrete::<S, D>,
            );
            run(deserializer, seed, label)
        }
    }
}

fn run_deferred_label_direct<'de, S: DeserializeSeed<'de>, D: Deserializer<'de>>(
    deserializer: D,
    label: FieldLabel<'_>,
    unlabeled: S,
    _labeled: S,
) -> Result<S::Value, D::Error> {
    deserializer.deserialize_newtype_struct("", NestedLabelVisitor { seed: unlabeled, label })
}

fn run_deferred_label_concrete<'de, S: DeserializeSeed<'de>, D: Deserializer<'de>>(
    deserializer: D,
    label: FieldLabel<'_>,
    _unlabeled: S,
    labeled: S,
) -> Result<S::Value, D::Error> {
    crate::boundary::serde::prefix_structural_err(labeled.deserialize(deserializer), label)
}

type DeferredLabelFn<'de, S, D> =
    fn(
        D,
        FieldLabel<'_>,
        S,
        S,
    ) -> Result<<S as DeserializeSeed<'de>>::Value, <D as Deserializer<'de>>::Error>;

/// Deserialize a container seed that emits [`FieldLabel`] structural errors
/// (`missing_field`, `duplicate_field`, `unknown_field`), deferring `label`
/// onto [`NestedLabelVisitor`] when running directly inside an outer
/// [`LabeledDeserializer`] so structured field errors survive intact.
#[inline]
pub(crate) fn deserialize_seed_deferring_label<'de, S, D>(
    deserializer: D,
    label: FieldLabel<'_>,
    unlabeled: S,
    labeled: S,
) -> Result<S::Value, D::Error>
where
    S: DeserializeSeed<'de>,
    D: Deserializer<'de>,
{
    match label {
        FieldLabel::None => unlabeled.deserialize(deserializer),
        FieldLabel::Single(_)
        | FieldLabel::Nested(_, _)
        | FieldLabel::Index(_, _)
        | FieldLabel::Key(_, _) => {
            let run: DeferredLabelFn<'de, S, D> = select_by_bool(
                is_labeled_deserializer::<D>(),
                run_deferred_label_direct::<S, D>,
                run_deferred_label_concrete::<S, D>,
            );
            run(deserializer, label, unlabeled, labeled)
        }
    }
}

fn run_labeled_struct_direct<'de, T, V, D>(
    deserializer: D,
    label: FieldLabel<'_>,
    _name: &'static str,
    _fields: &'static [&'static str],
    _visitor: V,
) -> Result<T, D::Error>
where
    T: Deserialize<'de>,
    V: Visitor<'de, Value = T>,
    D: Deserializer<'de>,
{
    deserializer
        .deserialize_newtype_struct("", NestedLabelVisitor { seed: PhantomData::<T>, label })
}

fn run_labeled_struct_concrete<'de, T, V, D>(
    deserializer: D,
    label: FieldLabel<'_>,
    name: &'static str,
    fields: &'static [&'static str],
    visitor: V,
) -> Result<T, D::Error>
where
    T: Deserialize<'de>,
    V: Visitor<'de, Value = T>,
    D: Deserializer<'de>,
{
    crate::boundary::serde::prefix_structural_err(
        deserializer.deserialize_struct(name, fields, visitor),
        label,
    )
}

type LabeledStructFn<'de, T, V, D> = fn(
    D,
    FieldLabel<'_>,
    &'static str,
    &'static [&'static str],
    V,
) -> Result<T, <D as Deserializer<'de>>::Error>;

/// Deserialize a generated `#[verin::model]` struct while carrying `label`.
///
/// When running directly inside an outer [`LabeledDeserializer`] with a
/// non-empty `label`, delegates to `T::deserialize` (which runs
/// `T::deserialize_labeled` with [`FieldLabel::None`]) under
/// [`NestedLabelVisitor`], preserving structured `missing_field`,
/// `duplicate_field`, and `unknown_field` errors (including expected field
/// lists) until outermost error materialization.
///
/// # Errors
///
/// Returns a `serde` error if decoding or model validation fails.
#[doc(hidden)]
#[inline]
pub fn deserialize_labeled_struct<'de, T, V, D>(
    deserializer: D,
    label: FieldLabel<'_>,
    name: &'static str,
    fields: &'static [&'static str],
    visitor: V,
) -> Result<T, D::Error>
where
    T: Deserialize<'de>,
    V: Visitor<'de, Value = T>,
    D: Deserializer<'de>,
{
    match label {
        FieldLabel::None => deserializer.deserialize_struct(name, fields, visitor),
        FieldLabel::Single(_)
        | FieldLabel::Nested(_, _)
        | FieldLabel::Index(_, _)
        | FieldLabel::Key(_, _) => {
            let run: LabeledStructFn<'de, T, V, D> = select_by_bool(
                is_labeled_deserializer::<D>(),
                run_labeled_struct_direct::<T, V, D>,
                run_labeled_struct_concrete::<T, V, D>,
            );
            run(deserializer, label, name, fields, visitor)
        }
    }
}

/// Maximum UTF-8 byte length of a captured map key in Serde error paths.
const MAX_KEY_LABEL_BYTES: usize = 64;

/// Stack-only scalar key snapshot taken before moving `VisitVal` into the
/// target visitor. Borrowed strings and byte slices copy only the slice
/// reference (zero allocation, zero UTF-8 scan before the visitor accepts the
/// key); owned buffers snapshot at most [`MAX_KEY_LABEL_BYTES`] bytes onto the
/// stack and only materialize a `String` if the key visitor succeeds.
enum KeySnapshot<'a, 'de> {
    None,
    Bool(bool),
    Signed(i128),
    Unsigned(u128),
    Char(char),
    Str(&'a str),
    BorrowedStr(&'de str),
    Bytes(&'a [u8]),
    BorrowedBytes(&'de [u8]),
    Owned { buf: [u8; MAX_KEY_LABEL_BYTES], len: usize, truncated: bool },
}

pub(crate) fn bounded_str_prefix_with_cap(s: &str, max_bytes: usize) -> (&str, bool) {
    if s.len() <= max_bytes {
        (s, false)
    } else {
        (&s[..s.floor_char_boundary(max_bytes.saturating_sub(3))], true)
    }
}

fn bounded_str_prefix(s: &str) -> (&str, bool) {
    bounded_str_prefix_with_cap(s, MAX_KEY_LABEL_BYTES)
}

pub(crate) fn bounded_utf8_prefix_with_cap(bytes: &[u8], max_bytes: usize) -> Option<(&str, bool)> {
    if bytes.len() <= max_bytes {
        return core::str::from_utf8(bytes).ok().map(|text| (text, false));
    }
    let head = &bytes[..max_bytes.saturating_sub(3)];
    match core::str::from_utf8(head) {
        Ok(text) => Some((text, true)),
        Err(err) if err.error_len().is_none() => {
            core::str::from_utf8(&head[..err.valid_up_to()]).ok().map(|text| (text, true))
        }
        Err(_) => None,
    }
}

fn bounded_utf8_prefix(bytes: &[u8]) -> Option<(&str, bool)> {
    bounded_utf8_prefix_with_cap(bytes, MAX_KEY_LABEL_BYTES)
}

fn snapshot_owned(text: &str, truncated: bool) -> KeySnapshot<'static, 'static> {
    let mut buf = [0u8; MAX_KEY_LABEL_BYTES];
    let len = text.len();
    buf[..len].copy_from_slice(text.as_bytes());
    KeySnapshot::Owned { buf, len, truncated }
}

fn format_key_label(text: &str, truncated: bool) -> String {
    if truncated {
        let mut out = String::with_capacity(text.len() + 3);
        out.push_str(text);
        out.push_str("...");
        out
    } else {
        String::from(text)
    }
}

fn snapshot_scalar_key<'a, 'de>(val: &VisitVal<'a, 'de>) -> KeySnapshot<'a, 'de> {
    match val {
        VisitVal::Bool(v) => KeySnapshot::Bool(*v),
        VisitVal::I8(v) => KeySnapshot::Signed(i128::from(*v)),
        VisitVal::I16(v) => KeySnapshot::Signed(i128::from(*v)),
        VisitVal::I32(v) => KeySnapshot::Signed(i128::from(*v)),
        VisitVal::I64(v) => KeySnapshot::Signed(i128::from(*v)),
        VisitVal::I128(v) => KeySnapshot::Signed(*v),
        VisitVal::U8(v) => KeySnapshot::Unsigned(u128::from(*v)),
        VisitVal::U16(v) => KeySnapshot::Unsigned(u128::from(*v)),
        VisitVal::U32(v) => KeySnapshot::Unsigned(u128::from(*v)),
        VisitVal::U64(v) => KeySnapshot::Unsigned(u128::from(*v)),
        VisitVal::U128(v) => KeySnapshot::Unsigned(*v),
        VisitVal::Char(v) => KeySnapshot::Char(*v),
        VisitVal::Str(v) => KeySnapshot::Str(v),
        VisitVal::BorrowedStr(v) => KeySnapshot::BorrowedStr(v),
        VisitVal::Bytes(v) => KeySnapshot::Bytes(v),
        VisitVal::BorrowedBytes(v) => KeySnapshot::BorrowedBytes(v),
        VisitVal::String(v) => {
            let (text, truncated) = bounded_str_prefix(v);
            snapshot_owned(text, truncated)
        }
        VisitVal::ByteBuf(v) => bounded_utf8_prefix(v)
            .map_or(KeySnapshot::None, |(text, truncated)| snapshot_owned(text, truncated)),
        _ => KeySnapshot::None,
    }
}

impl<'a> KeySnapshot<'a, 'a> {
    fn into_label(self) -> Option<String> {
        match self {
            Self::None => None,
            Self::Bool(v) => Some(format!("{v}")),
            Self::Signed(v) => Some(format!("{v}")),
            Self::Unsigned(v) => Some(format!("{v}")),
            Self::Char(v) => Some(format!("{v}")),
            Self::Str(v) | Self::BorrowedStr(v) => {
                let (text, truncated) = bounded_str_prefix(v);
                Some(format_key_label(text, truncated))
            }
            Self::Bytes(v) | Self::BorrowedBytes(v) => {
                bounded_utf8_prefix(v).map(|(text, truncated)| format_key_label(text, truncated))
            }
            Self::Owned { buf, len, truncated } => {
                core::str::from_utf8(&buf[..len]).ok().map(|text| format_key_label(text, truncated))
            }
        }
    }
}

/// Returns `true` when `msg` is a standard Serde structural data error
/// (`invalid type`, `invalid value`, `invalid length`, or `unknown variant`)
/// rather than a wire syntax, EOF, I/O, or already-labeled error.
///
/// `serde_json` formats `ErrorCode::ExpectedNumericKey` as
/// `"invalid value: expected key to be a number in quotes"` even though it
/// classifies as `Category::Syntax`; exclude it so syntax errors stay intact.
#[inline]
pub(crate) fn is_structural_data_msg(msg: &str) -> bool {
    msg.starts_with("invalid type: ")
        || (msg.starts_with("invalid value: ")
            && !msg.starts_with("invalid value: expected key to be a number in quotes"))
        || msg.starts_with("invalid length ")
        || msg.starts_with("unknown variant ")
}

#[inline]
pub(crate) fn structural_body(body: Option<&str>) -> Option<&str> {
    body.filter(|text| is_structural_data_msg(text))
}

/// Maximum rejected `Unexpected::{Bytes,Str,Other}` byte length copied into
/// [`OwnedUnexpected`]. Larger rejected inputs fall back to static category
/// markers so rejected multi-megabyte payloads are never copied into the error.
const MAX_UNEXPECTED_BYTES: usize = 256;

enum UnexpectedKind {
    Type,
    Value,
}

enum OwnedUnexpected {
    Bool(bool),
    Unsigned(u64),
    Signed(i64),
    Float(f64),
    Char(char),
    Str(String),
    OversizedStr,
    Bytes(Vec<u8>),
    OversizedBytes,
    Unit,
    Option,
    NewtypeStruct,
    Seq,
    Map,
    Enum,
    UnitVariant,
    NewtypeVariant,
    TupleVariant,
    StructVariant,
    Other(String),
    OversizedOther,
}

impl OwnedUnexpected {
    fn from_unexpected(unexp: Unexpected<'_>) -> Self {
        match unexp {
            Unexpected::Bool(v) => Self::Bool(v),
            Unexpected::Unsigned(v) => Self::Unsigned(v),
            Unexpected::Signed(v) => Self::Signed(v),
            Unexpected::Float(v) => Self::Float(v),
            Unexpected::Char(v) => Self::Char(v),
            Unexpected::Str(v) => {
                if v.len() <= MAX_UNEXPECTED_BYTES {
                    Self::Str(String::from(v))
                } else {
                    Self::OversizedStr
                }
            }
            Unexpected::Bytes(v) => {
                if v.len() <= MAX_UNEXPECTED_BYTES {
                    Self::Bytes(v.to_vec())
                } else {
                    Self::OversizedBytes
                }
            }
            Unexpected::Unit => Self::Unit,
            Unexpected::Option => Self::Option,
            Unexpected::NewtypeStruct => Self::NewtypeStruct,
            Unexpected::Seq => Self::Seq,
            Unexpected::Map => Self::Map,
            Unexpected::Enum => Self::Enum,
            Unexpected::UnitVariant => Self::UnitVariant,
            Unexpected::NewtypeVariant => Self::NewtypeVariant,
            Unexpected::TupleVariant => Self::TupleVariant,
            Unexpected::StructVariant => Self::StructVariant,
            Unexpected::Other(v) => {
                if v.len() <= MAX_UNEXPECTED_BYTES {
                    Self::Other(String::from(v))
                } else {
                    Self::OversizedOther
                }
            }
        }
    }

    fn as_unexpected(&self) -> Unexpected<'_> {
        match self {
            Self::Bool(v) => Unexpected::Bool(*v),
            Self::Unsigned(v) => Unexpected::Unsigned(*v),
            Self::Signed(v) => Unexpected::Signed(*v),
            Self::Float(v) => Unexpected::Float(*v),
            Self::Char(v) => Unexpected::Char(*v),
            Self::Str(v) => Unexpected::Str(v),
            Self::OversizedStr => Unexpected::Other("string"),
            Self::Bytes(v) => Unexpected::Bytes(v),
            Self::OversizedBytes => Unexpected::Other("byte array"),
            Self::Unit => Unexpected::Unit,
            Self::Option => Unexpected::Option,
            Self::NewtypeStruct => Unexpected::NewtypeStruct,
            Self::Seq => Unexpected::Seq,
            Self::Map => Unexpected::Map,
            Self::Enum => Unexpected::Enum,
            Self::UnitVariant => Unexpected::UnitVariant,
            Self::NewtypeVariant => Unexpected::NewtypeVariant,
            Self::TupleVariant => Unexpected::TupleVariant,
            Self::StructVariant => Unexpected::StructVariant,
            Self::Other(v) => Unexpected::Other(v),
            Self::OversizedOther => Unexpected::Other("value"),
        }
    }
}

enum CustomKind {
    Message(String),
    Unexpected { kind: UnexpectedKind, unexp: OwnedUnexpected, exp: String },
    InvalidLength { len: usize, exp: String },
    UnknownVariant { variant: String, expected: &'static [&'static str] },
    UnknownField { field: String, expected: &'static [&'static str] },
    MissingField(&'static str),
    DuplicateField(&'static str),
}

impl CustomKind {
    fn to_error<E: de::Error>(&self) -> E {
        match self {
            Self::Message(msg) => E::custom(msg),
            Self::Unexpected { kind, unexp, exp } => {
                let expected = exp.as_str();
                match kind {
                    UnexpectedKind::Type => E::invalid_type(unexp.as_unexpected(), &expected),
                    UnexpectedKind::Value => E::invalid_value(unexp.as_unexpected(), &expected),
                }
            }
            Self::InvalidLength { len, exp } => {
                let expected = exp.as_str();
                E::invalid_length(*len, &expected)
            }
            Self::UnknownVariant { variant, expected } => E::unknown_variant(variant, expected),
            Self::UnknownField { field, expected } => E::unknown_field(field, expected),
            Self::MissingField(field) => E::missing_field(field),
            Self::DuplicateField(field) => E::duplicate_field(field),
        }
    }

    fn is_structural(&self) -> bool {
        match self {
            Self::Message(msg) => is_structural_data_msg(msg),
            Self::Unexpected { .. }
            | Self::InvalidLength { .. }
            | Self::UnknownVariant { .. }
            | Self::UnknownField { .. }
            | Self::MissingField(_)
            | Self::DuplicateField(_) => true,
        }
    }
}

struct CustomError {
    prefix: String,
    kind: CustomKind,
}

impl CustomError {
    const fn new(kind: CustomKind) -> Self {
        Self { prefix: String::new(), kind }
    }

    fn prepend_prefix(&mut self, label: &str) {
        self.prefix.insert_str(0, label);
    }

    fn into_error<E: de::Error>(self, outer: FieldLabel<'_>) -> E {
        if matches!(outer, FieldLabel::None) && self.prefix.is_empty() {
            return self.kind.to_error::<E>();
        }
        match self.kind {
            CustomKind::Message(msg) => E::custom(format_args!("{outer}{}{msg}", self.prefix)),
            structured => {
                let rendered = render_labeled_err(
                    is_display_transparent::<E>(),
                    &|| format!("{}", structured.to_error::<E>()),
                    &|| format!("{}", structured.to_error::<Native>()),
                );
                E::custom(format_args!("{outer}{}{rendered}", self.prefix))
            }
        }
    }
}

impl Display for CustomError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.prefix, self.kind.to_error::<Native>())
    }
}

impl Debug for CustomError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(&format!("{self}"), f)
    }
}

/// Internal error carrier crossing the type-erased [`Deserializer`] boundary.
///
/// Native wire errors from the underlying [`Deserializer`] are stored verbatim
/// in the enclosing slot while carrying their formatted cause text (`Stored`)
/// so syntax, EOF, I/O, and position metadata propagate untouched and
/// third-party wrappers formatting `{err}` still see the real cause. Data,
/// structural carrier, ingress-cap, domain, and model-field errors (`Custom`)
/// preserve structured Serde errors until the outermost concrete `de::Error`
/// formats them.
#[derive(Debug)]
enum ErasedError {
    Stored { idx: usize, msg: String },
    Internal(&'static str),
    Custom(CustomError),
}

#[inline]
fn take_stored<E: de::Error>(errs: &mut [Option<E>], idx: usize, msg: String) -> E {
    match errs.get_mut(idx).and_then(Option::take) {
        Some(err) => err,
        None => E::custom(msg),
    }
}

impl ErasedError {
    fn prepend_prefix(mut self, label: &str) -> Self {
        if let Self::Custom(ref mut custom) = self {
            custom.prepend_prefix(label);
        }
        self
    }

    fn prepend_structural_prefix(mut self, label: &str) -> Self {
        if let Self::Custom(ref mut custom) = self
            && custom.prefix.is_empty()
            && custom.kind.is_structural()
        {
            custom.prepend_prefix(label);
        }
        self
    }

    #[inline]
    fn into_error<E: de::Error>(self, errs: &mut [Option<E>], label: FieldLabel<'_>) -> E {
        match self {
            Self::Stored { idx, msg } => take_stored(errs, idx, msg),
            Self::Internal(msg) => E::custom(msg),
            Self::Custom(custom) => custom.into_error(label),
        }
    }
}

impl Display for ErasedError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stored { msg, .. } => f.write_str(msg),
            Self::Internal(msg) => f.write_str(msg),
            Self::Custom(custom) => Display::fmt(custom, f),
        }
    }
}

impl core::error::Error for ErasedError {}

fn bounded_owned_str(s: &str, max_bytes: usize) -> String {
    let (prefix, truncated) = bounded_str_prefix_with_cap(s, max_bytes);
    if truncated {
        let mut out = String::with_capacity(prefix.len() + 3);
        out.push_str(prefix);
        out.push_str("...");
        out
    } else {
        String::from(prefix)
    }
}

impl de::Error for ErasedError {
    fn custom<T: Display>(msg: T) -> Self {
        make_custom_erased(type_name::<T>(), &msg)
    }

    fn invalid_type(unexp: Unexpected<'_>, exp: &dyn Expected) -> Self {
        Self::Custom(CustomError::new(CustomKind::Unexpected {
            kind: UnexpectedKind::Type,
            unexp: OwnedUnexpected::from_unexpected(unexp),
            exp: format!("{exp}"),
        }))
    }

    fn invalid_value(unexp: Unexpected<'_>, exp: &dyn Expected) -> Self {
        Self::Custom(CustomError::new(CustomKind::Unexpected {
            kind: UnexpectedKind::Value,
            unexp: OwnedUnexpected::from_unexpected(unexp),
            exp: format!("{exp}"),
        }))
    }

    fn invalid_length(len: usize, exp: &dyn Expected) -> Self {
        Self::Custom(CustomError::new(CustomKind::InvalidLength { len, exp: format!("{exp}") }))
    }

    fn unknown_variant(variant: &str, expected: &'static [&'static str]) -> Self {
        Self::Custom(CustomError::new(CustomKind::UnknownVariant {
            variant: bounded_owned_str(variant, MAX_UNEXPECTED_BYTES),
            expected,
        }))
    }

    fn unknown_field(field: &str, expected: &'static [&'static str]) -> Self {
        Self::Custom(CustomError::new(CustomKind::UnknownField {
            field: bounded_owned_str(field, MAX_UNEXPECTED_BYTES),
            expected,
        }))
    }

    fn missing_field(field: &'static str) -> Self {
        Self::Custom(CustomError::new(CustomKind::MissingField(field)))
    }

    fn duplicate_field(field: &'static str) -> Self {
        Self::Custom(CustomError::new(CustomKind::DuplicateField(field)))
    }
}

#[inline]
fn take_slot<T>(slot: &mut Option<T>, msg: &'static str) -> Result<T, ErasedError> {
    match slot.take() {
        Some(value) => Ok(value),
        None => Err(ErasedError::Internal(msg)),
    }
}

#[inline]
fn take_pair<K, V>(kslot: &mut Option<K>, vslot: &mut Option<V>) -> Result<(K, V), ErasedError> {
    match (kslot.take(), vslot.take()) {
        (Some(k), Some(v)) => Ok((k, v)),
        _ => Err(ErasedError::Internal("map entry missing")),
    }
}

#[inline]
fn store_and_erase<E: de::Error>(err: E, errs: &mut Vec<Option<E>>) -> ErasedError {
    let msg = format!("{err}");
    if let Some(body) = structural_body(strip_error_decoration::<E>(&msg)) {
        return ErasedError::Custom(CustomError::new(CustomKind::Message(String::from(body))));
    }
    let idx = errs.len();
    errs.push(Some(err));
    ErasedError::Stored { idx, msg }
}

// Custom seed errors cross an underlying `Deserializer` / `MapAccess` via a
// private tagged sentinel (`\0__verin_c0\0` or `\0__verin_c1\0`) because
// `serde::de::Error` has no `'static` bound, no `PartialEq`, and no typed
// payload slot. `CustomTagFinder` recovers the verbatim tag, its
// `str::escape_default` form (`\u{0}__verin_c{0|1}\u{0}`), and its `Debug`
// string-escape form (`\0__verin_c{0|1}\0`, used by formats such as
// `ciborium`) so labels and seed error identity survive for formats whose
// `de::Error::custom` retains or standard-escapes message text. When a format
// rewrites `custom()` text in some other way, the underlying format's error
// comes back unchanged and without a label, and if that error includes its own
// rendering of the tag, that rendering can reach the user. Tag-like text
// immediately before a real tag (such as `\0__verin_c1` right before
// `\0__verin_c0\0`) can also be misread as tag 1 using tag 0's opening NUL as
// its closing NUL (returning the format error unchanged if slot 1 is empty, or
// the wrong seed error if both slots are full).
const TAG_PRIMARY: u8 = b'0';
const TAG_SECONDARY: u8 = b'1';

struct CustomTag(u8);

impl Display for CustomTag {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0 == TAG_PRIMARY { "\0__verin_c0\0" } else { "\0__verin_c1\0" })
    }
}

struct TagMatcher {
    prefix: &'static [u8],
    suffix: &'static [u8],
    prefix_matched: usize,
    tag: Option<u8>,
    suffix_matched: usize,
    found: Option<u8>,
}

impl TagMatcher {
    const fn new(prefix: &'static [u8], suffix: &'static [u8]) -> Self {
        Self { prefix, suffix, prefix_matched: 0, tag: None, suffix_matched: 0, found: None }
    }

    fn push(&mut self, byte: u8) {
        if let Some(tag) = self.tag {
            if byte == self.suffix[self.suffix_matched] {
                self.suffix_matched += 1;
                if self.suffix_matched == self.suffix.len() {
                    self.found = Some(tag);
                }
            } else {
                self.tag = None;
                self.suffix_matched = 0;
                self.prefix_matched = usize::from(byte == self.prefix[0]);
            }
        } else if self.prefix_matched == self.prefix.len() {
            if matches!(byte, TAG_PRIMARY | TAG_SECONDARY) {
                self.tag = Some(byte);
            } else {
                self.prefix_matched = usize::from(byte == self.prefix[0]);
            }
        } else if byte == self.prefix[self.prefix_matched] {
            self.prefix_matched += 1;
        } else {
            self.prefix_matched = usize::from(byte == self.prefix[0]);
        }
    }
}

struct CustomTagFinder {
    raw: TagMatcher,
    escaped: TagMatcher,
    debug_escaped: TagMatcher,
}

impl CustomTagFinder {
    fn found(&self) -> Option<u8> {
        self.raw.found.or(self.escaped.found).or(self.debug_escaped.found)
    }
}

impl fmt::Write for CustomTagFinder {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.found().is_some() {
            return Ok(());
        }
        for &byte in s.as_bytes() {
            self.raw.push(byte);
            self.escaped.push(byte);
            self.debug_escaped.push(byte);
            if self.found().is_some() {
                return Ok(());
            }
        }
        Ok(())
    }
}

fn find_custom_tag(err: &dyn Display) -> Option<u8> {
    let mut finder = CustomTagFinder {
        raw: TagMatcher::new(b"\0__verin_c", b"\0"),
        escaped: TagMatcher::new(b"\\u{0}__verin_c", b"\\u{0}"),
        debug_escaped: TagMatcher::new(b"\\0__verin_c", b"\\0"),
    };
    let _ = write!(finder, "{err}");
    finder.found()
}

fn take_tagged_custom(
    err: &dyn Display,
    first: &mut Option<ErasedError>,
    second: &mut Option<ErasedError>,
) -> Option<ErasedError> {
    if first.is_none() && second.is_none() {
        return None;
    }
    match find_custom_tag(err) {
        Some(TAG_PRIMARY) => first.take(),
        Some(TAG_SECONDARY) => second.take(),
        _ => None,
    }
}

#[inline]
fn finish_inner<E: de::Error>(
    res: Result<(), ErasedError>,
    errs: &mut [Option<E>],
    out_erased: &mut Option<ErasedError>,
    tag: u8,
) -> Result<(), E> {
    match res {
        Ok(()) => Ok(()),
        Err(ErasedError::Stored { idx, msg }) => Err(take_stored(errs, idx, msg)),
        Err(ErasedError::Internal(msg)) => Err(E::custom(msg)),
        Err(custom @ ErasedError::Custom(_)) => {
            *out_erased = Some(custom);
            Err(E::custom(CustomTag(tag)))
        }
    }
}

#[inline]
fn finish_erased<T, E: de::Error>(
    res: Result<T, E>,
    errs: &mut Vec<Option<E>>,
    mut first: Option<ErasedError>,
    mut second: Option<ErasedError>,
) -> Result<T, ErasedError> {
    match res {
        Ok(value) => Ok(value),
        Err(err) => match take_tagged_custom(&err, &mut first, &mut second) {
            Some(inner) => Err(inner),
            None => Err(store_and_erase(err, errs)),
        },
    }
}

enum DeReq {
    Any,
    Bool,
    I8,
    I16,
    I32,
    I64,
    I128,
    U8,
    U16,
    U32,
    U64,
    U128,
    F32,
    F64,
    Char,
    Str,
    String,
    Bytes,
    ByteBuf,
    Option,
    Unit,
    UnitStruct(&'static str),
    NewtypeStruct(&'static str),
    Seq,
    Tuple(usize),
    TupleStruct(&'static str, usize),
    Map,
    Struct(&'static str, &'static [&'static str]),
    Enum(&'static str, &'static [&'static str]),
    Identifier,
    IgnoredAny,
}

enum VisitVal<'a, 'de> {
    Bool(bool),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    I128(i128),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
    F32(f32),
    F64(f64),
    Char(char),
    Str(&'a str),
    BorrowedStr(&'de str),
    String(String),
    Bytes(&'a [u8]),
    BorrowedBytes(&'de [u8]),
    ByteBuf(Vec<u8>),
    None,
    Some(&'a mut dyn ErasedDe<'de>),
    Unit,
    NewtypeStruct(&'a mut dyn ErasedDe<'de>, Option<&'a mut Option<String>>),
    Seq(&'a mut dyn ErasedSeq<'de>),
    Map(&'a mut dyn ErasedMap<'de>),
    Enum(&'a mut dyn ErasedEnum<'de>),
}

enum VariantReq<'a, 'de> {
    Unit,
    Newtype(&'a mut dyn ErasedSeed<'de>),
    Tuple(usize, &'a mut dyn ErasedVisitor<'de>),
    Struct(&'static [&'static str], &'a mut dyn ErasedVisitor<'de>),
}

trait ErasedDe<'de> {
    fn run(
        &mut self,
        req: DeReq,
        visitor: &mut dyn ErasedVisitor<'de>,
        key_out: Option<&mut Option<String>>,
    ) -> Result<(), ErasedError>;
    fn is_human_readable(&self) -> bool;
}

trait ErasedVisitor<'de> {
    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result;
    fn visit(&mut self, val: VisitVal<'_, 'de>) -> Result<(), ErasedError>;
}

trait ErasedSeed<'de> {
    fn run(&mut self, de: &mut dyn ErasedDe<'de>) -> Result<(), ErasedError>;
}

trait ErasedSeq<'de> {
    fn next_element(&mut self, seed: &mut dyn ErasedSeed<'de>) -> Result<bool, ErasedError>;
    fn size_hint(&self) -> Option<usize>;
}

trait ErasedMap<'de> {
    fn next_key(&mut self, seed: &mut dyn ErasedSeed<'de>) -> Result<bool, ErasedError>;
    fn next_value(&mut self, seed: &mut dyn ErasedSeed<'de>) -> Result<(), ErasedError>;
    fn next_entry(
        &mut self,
        kseed: &mut dyn ErasedSeed<'de>,
        vseed: &mut dyn ErasedSeed<'de>,
    ) -> Result<bool, ErasedError>;
    fn size_hint(&self) -> Option<usize>;
}

trait ErasedVariant<'de> {
    fn run_variant(&mut self, req: VariantReq<'_, 'de>) -> Result<(), ErasedError>;
}

trait ErasedEnum<'de>: ErasedVariant<'de> {
    fn variant_seed(&mut self, seed: &mut dyn ErasedSeed<'de>) -> Result<(), ErasedError>;
}

struct DeSlot<'de, D: Deserializer<'de>> {
    de: Option<D>,
    errs: Vec<Option<D::Error>>,
}

impl<'de, D: Deserializer<'de>> DeSlot<'de, D> {
    #[inline]
    fn finish_result<T>(
        &mut self,
        res: Result<T, ErasedError>,
        label: FieldLabel<'_>,
    ) -> Result<T, D::Error> {
        match res {
            Ok(value) => Ok(value),
            Err(err) => Err(err.into_error(&mut self.errs, label)),
        }
    }
}

impl<'de, D: Deserializer<'de>> ErasedDe<'de> for DeSlot<'de, D> {
    fn run(
        &mut self,
        req: DeReq,
        visitor: &mut dyn ErasedVisitor<'de>,
        key_out: Option<&mut Option<String>>,
    ) -> Result<(), ErasedError> {
        let Some(de) = self.de.take() else {
            return Err(ErasedError::Internal("deserializer already consumed"));
        };
        let mut erased = None;
        let adapter = VisitorAdapter { visitor, erased: &mut erased, key_out };
        let res = match req {
            DeReq::Any => de.deserialize_any(adapter),
            DeReq::Bool => de.deserialize_bool(adapter),
            DeReq::I8 => de.deserialize_i8(adapter),
            DeReq::I16 => de.deserialize_i16(adapter),
            DeReq::I32 => de.deserialize_i32(adapter),
            DeReq::I64 => de.deserialize_i64(adapter),
            DeReq::I128 => de.deserialize_i128(adapter),
            DeReq::U8 => de.deserialize_u8(adapter),
            DeReq::U16 => de.deserialize_u16(adapter),
            DeReq::U32 => de.deserialize_u32(adapter),
            DeReq::U64 => de.deserialize_u64(adapter),
            DeReq::U128 => de.deserialize_u128(adapter),
            DeReq::F32 => de.deserialize_f32(adapter),
            DeReq::F64 => de.deserialize_f64(adapter),
            DeReq::Char => de.deserialize_char(adapter),
            DeReq::Str => de.deserialize_str(adapter),
            DeReq::String => de.deserialize_string(adapter),
            DeReq::Bytes => de.deserialize_bytes(adapter),
            DeReq::ByteBuf => de.deserialize_byte_buf(adapter),
            DeReq::Option => de.deserialize_option(adapter),
            DeReq::Unit => de.deserialize_unit(adapter),
            DeReq::UnitStruct(name) => de.deserialize_unit_struct(name, adapter),
            DeReq::NewtypeStruct(name) => de.deserialize_newtype_struct(name, adapter),
            DeReq::Seq => de.deserialize_seq(adapter),
            DeReq::Tuple(len) => de.deserialize_tuple(len, adapter),
            DeReq::TupleStruct(name, len) => de.deserialize_tuple_struct(name, len, adapter),
            DeReq::Map => de.deserialize_map(adapter),
            DeReq::Struct(name, fields) => de.deserialize_struct(name, fields, adapter),
            DeReq::Enum(name, variants) => de.deserialize_enum(name, variants, adapter),
            DeReq::Identifier => de.deserialize_identifier(adapter),
            DeReq::IgnoredAny => de.deserialize_ignored_any(adapter),
        };
        finish_erased(res, &mut self.errs, erased, None)
    }

    fn is_human_readable(&self) -> bool {
        match &self.de {
            Some(de) => de.is_human_readable(),
            None => true,
        }
    }
}

struct VisitorSlot<'de, V: Visitor<'de>> {
    visitor: Option<V>,
    out: Option<V::Value>,
}

impl<'de, V: Visitor<'de>> ErasedVisitor<'de> for VisitorSlot<'de, V> {
    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match &self.visitor {
            Some(visitor) => visitor.expecting(f),
            None => f.write_str("consumed visitor"),
        }
    }

    fn visit(&mut self, val: VisitVal<'_, 'de>) -> Result<(), ErasedError> {
        let Some(visitor) = self.visitor.take() else {
            return Err(ErasedError::Internal("visitor already consumed"));
        };
        let out = match val {
            VisitVal::Bool(v) => visitor.visit_bool(v),
            VisitVal::I8(v) => visitor.visit_i8(v),
            VisitVal::I16(v) => visitor.visit_i16(v),
            VisitVal::I32(v) => visitor.visit_i32(v),
            VisitVal::I64(v) => visitor.visit_i64(v),
            VisitVal::I128(v) => visitor.visit_i128(v),
            VisitVal::U8(v) => visitor.visit_u8(v),
            VisitVal::U16(v) => visitor.visit_u16(v),
            VisitVal::U32(v) => visitor.visit_u32(v),
            VisitVal::U64(v) => visitor.visit_u64(v),
            VisitVal::U128(v) => visitor.visit_u128(v),
            VisitVal::F32(v) => visitor.visit_f32(v),
            VisitVal::F64(v) => visitor.visit_f64(v),
            VisitVal::Char(v) => visitor.visit_char(v),
            VisitVal::Str(v) => visitor.visit_str(v),
            VisitVal::BorrowedStr(v) => visitor.visit_borrowed_str(v),
            VisitVal::String(v) => visitor.visit_string(v),
            VisitVal::Bytes(v) => visitor.visit_bytes(v),
            VisitVal::BorrowedBytes(v) => visitor.visit_borrowed_bytes(v),
            VisitVal::ByteBuf(v) => visitor.visit_byte_buf(v),
            VisitVal::None => visitor.visit_none(),
            VisitVal::Some(de) => {
                visitor.visit_some(LabeledDeserializer { inner: de, key_out: None })
            }
            VisitVal::Unit => visitor.visit_unit(),
            VisitVal::NewtypeStruct(de, key_out) => {
                visitor.visit_newtype_struct(LabeledDeserializer { inner: de, key_out })
            }
            VisitVal::Seq(seq) => visitor.visit_seq(LabeledSeqAccess { inner: seq }),
            VisitVal::Map(map) => visitor.visit_map(LabeledMapAccess { inner: map }),
            VisitVal::Enum(data) => visitor.visit_enum(LabeledEnumAccess { inner: data }),
        };
        match out {
            Ok(value) => {
                self.out = Some(value);
                Ok(())
            }
            Err(err) => Err(err),
        }
    }
}

struct SeedSlot<'de, S: DeserializeSeed<'de>> {
    seed: Option<S>,
    out: Option<S::Value>,
}

impl<'de, S: DeserializeSeed<'de>> ErasedSeed<'de> for SeedSlot<'de, S> {
    fn run(&mut self, de: &mut dyn ErasedDe<'de>) -> Result<(), ErasedError> {
        let Some(seed) = self.seed.take() else {
            return Err(ErasedError::Internal("seed already consumed"));
        };
        match seed.deserialize(LabeledDeserializer { inner: de, key_out: None }) {
            Ok(value) => {
                self.out = Some(value);
                Ok(())
            }
            Err(err) => Err(err),
        }
    }
}

struct SeedAdapter<'a, 'de> {
    seed: &'a mut dyn ErasedSeed<'de>,
    erased: &'a mut Option<ErasedError>,
    tag: u8,
}

impl<'de> DeserializeSeed<'de> for SeedAdapter<'_, 'de> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        let mut slot = DeSlot { de: Some(deserializer), errs: Vec::new() };
        let res = self.seed.run(&mut slot);
        finish_inner(res, &mut slot.errs, self.erased, self.tag)
    }
}

struct VisitorAdapter<'a, 'de> {
    visitor: &'a mut dyn ErasedVisitor<'de>,
    erased: &'a mut Option<ErasedError>,
    key_out: Option<&'a mut Option<String>>,
}

impl<'de> VisitorAdapter<'_, 'de> {
    #[inline]
    fn finish_direct<E: de::Error>(self, val: VisitVal<'_, 'de>) -> Result<(), E> {
        let snap =
            if self.key_out.is_some() { snapshot_scalar_key(&val) } else { KeySnapshot::None };
        let res = self.visitor.visit(val);
        if res.is_ok()
            && let Some(slot) = self.key_out
        {
            *slot = snap.into_label();
        }
        finish_inner(res, &mut [], self.erased, TAG_PRIMARY)
    }
}

macro_rules! forward_adapter_visit {
    ($($method:ident($ty:ty) => $variant:ident),* $(,)?) => {
        $(
            #[inline]
            fn $method<E: de::Error>(self, v: $ty) -> Result<(), E> {
                self.finish_direct(VisitVal::$variant(v))
            }
        )*
    };
}

impl<'de> Visitor<'de> for VisitorAdapter<'_, 'de> {
    type Value = ();

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.visitor.expecting(f)
    }

    forward_adapter_visit!(
        visit_bool(bool) => Bool,
        visit_i8(i8) => I8,
        visit_i16(i16) => I16,
        visit_i32(i32) => I32,
        visit_i64(i64) => I64,
        visit_i128(i128) => I128,
        visit_u8(u8) => U8,
        visit_u16(u16) => U16,
        visit_u32(u32) => U32,
        visit_u64(u64) => U64,
        visit_u128(u128) => U128,
        visit_f32(f32) => F32,
        visit_f64(f64) => F64,
        visit_char(char) => Char,
        visit_str(&str) => Str,
        visit_borrowed_str(&'de str) => BorrowedStr,
        visit_string(String) => String,
        visit_bytes(&[u8]) => Bytes,
        visit_borrowed_bytes(&'de [u8]) => BorrowedBytes,
        visit_byte_buf(Vec<u8>) => ByteBuf,
    );

    #[inline]
    fn visit_none<E: de::Error>(self) -> Result<(), E> {
        self.finish_direct(VisitVal::None)
    }

    #[inline]
    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        let mut slot = DeSlot { de: Some(deserializer), errs: Vec::new() };
        let res = self.visitor.visit(VisitVal::Some(&mut slot));
        finish_inner(res, &mut slot.errs, self.erased, TAG_PRIMARY)
    }

    #[inline]
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        self.finish_direct(VisitVal::Unit)
    }

    #[inline]
    fn visit_newtype_struct<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        let mut slot = DeSlot { de: Some(deserializer), errs: Vec::new() };
        let res = self.visitor.visit(VisitVal::NewtypeStruct(&mut slot, self.key_out));
        finish_inner(res, &mut slot.errs, self.erased, TAG_PRIMARY)
    }

    #[inline]
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<(), A::Error> {
        let mut slot = SeqSlot { seq, errs: Vec::new() };
        let res = self.visitor.visit(VisitVal::Seq(&mut slot));
        finish_inner(res, &mut slot.errs, self.erased, TAG_PRIMARY)
    }

    #[inline]
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<(), A::Error> {
        let mut slot = MapSlot { map, errs: Vec::new() };
        let res = self.visitor.visit(VisitVal::Map(&mut slot));
        finish_inner(res, &mut slot.errs, self.erased, TAG_PRIMARY)
    }

    #[inline]
    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<(), A::Error> {
        let mut slot = EnumSlot { access: Some(data), variant: None, errs: Vec::new() };
        let res = self.visitor.visit(VisitVal::Enum(&mut slot));
        finish_inner(res, &mut slot.errs, self.erased, TAG_PRIMARY)
    }
}

struct SeqSlot<'de, A: SeqAccess<'de>> {
    seq: A,
    errs: Vec<Option<A::Error>>,
}

impl<'de, A: SeqAccess<'de>> ErasedSeq<'de> for SeqSlot<'de, A> {
    fn next_element(&mut self, seed: &mut dyn ErasedSeed<'de>) -> Result<bool, ErasedError> {
        let mut erased = None;
        let res =
            self.seq.next_element_seed(SeedAdapter { seed, erased: &mut erased, tag: TAG_PRIMARY });
        finish_erased(res, &mut self.errs, erased, None).map(|opt| opt.is_some())
    }

    fn size_hint(&self) -> Option<usize> {
        self.seq.size_hint()
    }
}

struct MapSlot<'de, A: MapAccess<'de>> {
    map: A,
    errs: Vec<Option<A::Error>>,
}

impl<'de, A: MapAccess<'de>> ErasedMap<'de> for MapSlot<'de, A> {
    fn next_key(&mut self, seed: &mut dyn ErasedSeed<'de>) -> Result<bool, ErasedError> {
        let mut erased = None;
        let res =
            self.map.next_key_seed(SeedAdapter { seed, erased: &mut erased, tag: TAG_PRIMARY });
        finish_erased(res, &mut self.errs, erased, None).map(|opt| opt.is_some())
    }

    fn next_value(&mut self, seed: &mut dyn ErasedSeed<'de>) -> Result<(), ErasedError> {
        let mut erased = None;
        let res =
            self.map.next_value_seed(SeedAdapter { seed, erased: &mut erased, tag: TAG_PRIMARY });
        finish_erased(res, &mut self.errs, erased, None)
    }

    fn next_entry(
        &mut self,
        kseed: &mut dyn ErasedSeed<'de>,
        vseed: &mut dyn ErasedSeed<'de>,
    ) -> Result<bool, ErasedError> {
        let mut kerased = None;
        let mut verased = None;
        let res = self.map.next_entry_seed(
            SeedAdapter { seed: kseed, erased: &mut kerased, tag: TAG_PRIMARY },
            SeedAdapter { seed: vseed, erased: &mut verased, tag: TAG_SECONDARY },
        );
        finish_erased(res, &mut self.errs, kerased, verased).map(|opt| opt.is_some())
    }

    fn size_hint(&self) -> Option<usize> {
        self.map.size_hint()
    }
}

struct EnumSlot<'de, A: EnumAccess<'de>> {
    access: Option<A>,
    variant: Option<A::Variant>,
    errs: Vec<Option<A::Error>>,
}

impl<'de, A: EnumAccess<'de>> ErasedVariant<'de> for EnumSlot<'de, A> {
    fn run_variant(&mut self, req: VariantReq<'_, 'de>) -> Result<(), ErasedError> {
        let Some(variant) = self.variant.take() else {
            return Err(ErasedError::Internal("variant already consumed"));
        };
        let mut erased = None;
        let res = match req {
            VariantReq::Unit => variant.unit_variant(),
            VariantReq::Newtype(seed) => variant.newtype_variant_seed(SeedAdapter {
                seed,
                erased: &mut erased,
                tag: TAG_PRIMARY,
            }),
            VariantReq::Tuple(len, visitor) => variant
                .tuple_variant(len, VisitorAdapter { visitor, erased: &mut erased, key_out: None }),
            VariantReq::Struct(fields, visitor) => variant.struct_variant(
                fields,
                VisitorAdapter { visitor, erased: &mut erased, key_out: None },
            ),
        };
        finish_erased(res, &mut self.errs, erased, None)
    }
}

impl<'de, A: EnumAccess<'de>> ErasedEnum<'de> for EnumSlot<'de, A> {
    fn variant_seed(&mut self, seed: &mut dyn ErasedSeed<'de>) -> Result<(), ErasedError> {
        let Some(access) = self.access.take() else {
            return Err(ErasedError::Internal("enum already consumed"));
        };
        let mut erased = None;
        let res = access.variant_seed(SeedAdapter { seed, erased: &mut erased, tag: TAG_PRIMARY });
        match finish_erased(res, &mut self.errs, erased, None) {
            Ok(((), variant)) => {
                self.variant = Some(variant);
                Ok(())
            }
            Err(err) => Err(err),
        }
    }
}

/// Concrete, non-generic [`Deserializer`] wrapper preventing polymorphic
/// recursion when recursive `#[verin::model]` or domain types nest inside
/// plain containers or third-party `Deserialize` types.
struct LabeledDeserializer<'a, 'de> {
    inner: &'a mut dyn ErasedDe<'de>,
    key_out: Option<&'a mut Option<String>>,
}

impl<'de> LabeledDeserializer<'_, 'de> {
    #[inline]
    fn run<V: Visitor<'de>>(self, req: DeReq, visitor: V) -> Result<V::Value, ErasedError> {
        let mut slot = VisitorSlot { visitor: Some(visitor), out: None };
        match self.inner.run(req, &mut slot, self.key_out) {
            Ok(()) => take_slot(&mut slot.out, "visitor output"),
            Err(err) => Err(err),
        }
    }
}

macro_rules! forward_labeled_de {
    ($($method:ident => $variant:ident),* $(,)?) => {
        $(
            #[inline]
            fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                self.run(DeReq::$variant, visitor)
            }
        )*
    };
}

impl<'de> Deserializer<'de> for LabeledDeserializer<'_, 'de> {
    type Error = ErasedError;

    forward_labeled_de!(
        deserialize_any => Any,
        deserialize_bool => Bool,
        deserialize_i8 => I8,
        deserialize_i16 => I16,
        deserialize_i32 => I32,
        deserialize_i64 => I64,
        deserialize_i128 => I128,
        deserialize_u8 => U8,
        deserialize_u16 => U16,
        deserialize_u32 => U32,
        deserialize_u64 => U64,
        deserialize_u128 => U128,
        deserialize_f32 => F32,
        deserialize_f64 => F64,
        deserialize_char => Char,
        deserialize_str => Str,
        deserialize_string => String,
        deserialize_bytes => Bytes,
        deserialize_byte_buf => ByteBuf,
        deserialize_option => Option,
        deserialize_unit => Unit,
        deserialize_seq => Seq,
        deserialize_map => Map,
        deserialize_identifier => Identifier,
        deserialize_ignored_any => IgnoredAny,
    );

    #[inline]
    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.run(DeReq::UnitStruct(name), visitor)
    }

    #[inline]
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let run: fn(Self, &'static str, V) -> Result<V::Value, ErasedError> = select_newtype_kind(
            classify_newtype_visitor(type_name::<V>()),
            run_newtype_nested_label::<V>,
            run_newtype_nested_structural::<V>,
            run_newtype_nested_key_capture::<V>,
            run_newtype_normal::<V>,
        );
        run(self, name, visitor)
    }

    #[inline]
    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.run(DeReq::Tuple(len), visitor)
    }

    #[inline]
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.run(DeReq::TupleStruct(name, len), visitor)
    }

    #[inline]
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.run(DeReq::Struct(name, fields), visitor)
    }

    #[inline]
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.run(DeReq::Enum(name, variants), visitor)
    }

    #[inline]
    fn is_human_readable(&self) -> bool {
        self.inner.is_human_readable()
    }
}

struct LabeledSeqAccess<'a, 'de> {
    inner: &'a mut dyn ErasedSeq<'de>,
}

impl<'de> SeqAccess<'de> for LabeledSeqAccess<'_, 'de> {
    type Error = ErasedError;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        let mut slot = SeedSlot { seed: Some(seed), out: None };
        match self.inner.next_element(&mut slot) {
            Ok(true) => take_slot(&mut slot.out, "sequence element").map(Some),
            Ok(false) => Ok(None),
            Err(err) => Err(err),
        }
    }

    #[inline]
    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint()
    }
}

struct LabeledMapAccess<'a, 'de> {
    inner: &'a mut dyn ErasedMap<'de>,
}

impl<'de> MapAccess<'de> for LabeledMapAccess<'_, 'de> {
    type Error = ErasedError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        let mut slot = SeedSlot { seed: Some(seed), out: None };
        match self.inner.next_key(&mut slot) {
            Ok(true) => take_slot(&mut slot.out, "map key").map(Some),
            Ok(false) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        let mut slot = SeedSlot { seed: Some(seed), out: None };
        match self.inner.next_value(&mut slot) {
            Ok(()) => take_slot(&mut slot.out, "map value"),
            Err(err) => Err(err),
        }
    }

    fn next_entry_seed<K: DeserializeSeed<'de>, V: DeserializeSeed<'de>>(
        &mut self,
        kseed: K,
        vseed: V,
    ) -> Result<Option<(K::Value, V::Value)>, Self::Error> {
        let mut kslot = SeedSlot { seed: Some(kseed), out: None };
        let mut vslot = SeedSlot { seed: Some(vseed), out: None };
        match self.inner.next_entry(&mut kslot, &mut vslot) {
            Ok(true) => take_pair(&mut kslot.out, &mut vslot.out).map(Some),
            Ok(false) => Ok(None),
            Err(err) => Err(err),
        }
    }

    #[inline]
    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint()
    }
}

struct LabeledEnumAccess<'a, 'de> {
    inner: &'a mut dyn ErasedEnum<'de>,
}

impl<'a, 'de> EnumAccess<'de> for LabeledEnumAccess<'a, 'de> {
    type Error = ErasedError;
    type Variant = LabeledVariantAccess<'a, 'de>;

    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), Self::Error> {
        let mut slot = SeedSlot { seed: Some(seed), out: None };
        match self.inner.variant_seed(&mut slot) {
            Ok(()) => take_slot(&mut slot.out, "enum variant")
                .map(|value| (value, LabeledVariantAccess { inner: self.inner })),
            Err(err) => Err(err),
        }
    }
}

struct LabeledVariantAccess<'a, 'de> {
    inner: &'a mut dyn ErasedVariant<'de>,
}

impl<'de> VariantAccess<'de> for LabeledVariantAccess<'_, 'de> {
    type Error = ErasedError;

    #[inline]
    fn unit_variant(self) -> Result<(), Self::Error> {
        self.inner.run_variant(VariantReq::Unit)
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, Self::Error> {
        let mut slot = SeedSlot { seed: Some(seed), out: None };
        match self.inner.run_variant(VariantReq::Newtype(&mut slot)) {
            Ok(()) => take_slot(&mut slot.out, "newtype variant"),
            Err(err) => Err(err),
        }
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let mut slot = VisitorSlot { visitor: Some(visitor), out: None };
        match self.inner.run_variant(VariantReq::Tuple(len, &mut slot)) {
            Ok(()) => take_slot(&mut slot.out, "tuple variant"),
            Err(err) => Err(err),
        }
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let mut slot = VisitorSlot { visitor: Some(visitor), out: None };
        match self.inner.run_variant(VariantReq::Struct(fields, &mut slot)) {
            Ok(()) => take_slot(&mut slot.out, "struct variant"),
            Err(err) => Err(err),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod deserialize_with_label {
        use alloc::boxed::Box;
        use alloc::collections::BTreeMap;
        use alloc::format;
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::fmt::{self, Formatter};
        use core::marker::PhantomData;

        use serde::de::{
            self, Deserialize, DeserializeSeed, Deserializer, EnumAccess, Error as _, Expected,
            MapAccess, SeqAccess, Unexpected, VariantAccess, Visitor,
        };

        use super::super::{
            CapturedKeySeed, CustomTag, DeReq, DeSlot, EnumSlot, ErasedDe as _, ErasedEnum as _,
            ErasedError, ErasedMap as _, ErasedProbe, ErasedSeed, ErasedVariant as _,
            ErasedVisitor as _, KeyCaptureMap, LabelDispatch, LabeledDeserializer,
            MAX_KEY_LABEL_BYTES, MAX_UNEXPECTED_BYTES, MapSlot, NestedKeyCaptureVisitor,
            NewtypeKind, SeedSlot, TAG_PRIMARY, TAG_SECONDARY, VariantReq, VisitVal,
            VisitorAdapter, VisitorSlot, deserialize_labeled_struct,
            deserialize_seed_capturing_key, deserialize_seed_deferring_label,
            deserialize_seed_prefixing_structural, deserialize_with_label, find_custom_tag,
            finish_erased, finish_inner, has_erased_probe, is_custom_erased,
            is_erased_error_by_name, is_labeled_deserializer_by_name, probe_erased, select_by_bool,
            select_label_dispatch, select_newtype_kind, snapshot_scalar_key, store_and_erase,
            take_pair, take_slot,
        };
        use crate::boundary::field_label::FieldLabel;
        use crate::boundary::serde::test_support::TestErr;
        use crate::boundary::serde::{
            DeserializeLabeled as _, StrCap, deserialize_capped_string_with_label,
        };
        use crate::{AtLeast, Refined};

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum ProbeFail {
            None,
            Enum,
            Seq,
            Map,
            Variant,
            Value,
        }

        #[derive(Clone, Copy)]
        struct ProbeDe {
            human: bool,
            fail: ProbeFail,
            u8_tag: u8,
        }

        impl ProbeDe {
            const OK: Self = Self { human: true, fail: ProbeFail::None, u8_tag: 1 };

            const fn with_u8(u8_tag: u8) -> Self {
                Self { u8_tag, ..Self::OK }
            }
        }

        struct ProbeSeq {
            has_next: bool,
            fail: bool,
            tag: u8,
        }

        impl<'de> SeqAccess<'de> for ProbeSeq {
            type Error = TestErr;

            fn next_element_seed<T: DeserializeSeed<'de>>(
                &mut self,
                seed: T,
            ) -> Result<Option<T::Value>, Self::Error> {
                if self.fail {
                    return Err(TestErr(String::from("seq-fail")));
                }
                if self.has_next {
                    self.has_next = false;
                    seed.deserialize(ProbeDe::with_u8(self.tag)).map(Some)
                } else {
                    Ok(None)
                }
            }

            fn size_hint(&self) -> Option<usize> {
                Some(usize::from(self.has_next))
            }
        }

        struct ProbeMap {
            state: u8,
            fail: bool,
            fail_value: bool,
            tag: u8,
        }

        impl<'de> MapAccess<'de> for ProbeMap {
            type Error = TestErr;

            fn next_key_seed<K: DeserializeSeed<'de>>(
                &mut self,
                seed: K,
            ) -> Result<Option<K::Value>, Self::Error> {
                if self.fail {
                    return Err(TestErr(String::from("map-fail")));
                }
                if self.state == 0 {
                    self.state = 1;
                    seed.deserialize(ProbeDe::with_u8(self.tag)).map(Some)
                } else {
                    Ok(None)
                }
            }

            fn next_value_seed<V: DeserializeSeed<'de>>(
                &mut self,
                seed: V,
            ) -> Result<V::Value, Self::Error> {
                if self.fail_value {
                    return Err(TestErr(String::from("val-fail")));
                }
                seed.deserialize(ProbeDe::OK)
            }

            fn next_entry_seed<K: DeserializeSeed<'de>, V: DeserializeSeed<'de>>(
                &mut self,
                kseed: K,
                vseed: V,
            ) -> Result<Option<(K::Value, V::Value)>, Self::Error> {
                if self.fail {
                    return Err(TestErr(String::from("entry-fail")));
                }
                if self.state == 0 {
                    self.state = 1;
                    Ok(Some((
                        kseed.deserialize(ProbeDe::with_u8(self.tag)).unwrap(),
                        vseed.deserialize(ProbeDe::OK).unwrap(),
                    )))
                } else {
                    Ok(None)
                }
            }

            fn size_hint(&self) -> Option<usize> {
                Some(usize::from(self.state == 0))
            }
        }

        struct ProbeEnum {
            fail: bool,
            fail_variant: bool,
        }

        struct ProbeVariant(bool);

        impl<'de> EnumAccess<'de> for ProbeEnum {
            type Error = TestErr;
            type Variant = ProbeVariant;

            fn variant_seed<V: DeserializeSeed<'de>>(
                self,
                seed: V,
            ) -> Result<(V::Value, Self::Variant), Self::Error> {
                if self.fail {
                    return Err(TestErr(String::from("enum-fail")));
                }
                let val = seed.deserialize(ProbeDe::OK).unwrap();
                Ok((val, ProbeVariant(self.fail_variant)))
            }
        }

        impl<'de> VariantAccess<'de> for ProbeVariant {
            type Error = TestErr;

            fn unit_variant(self) -> Result<(), Self::Error> {
                if self.0 { Err(TestErr(String::from("var-fail"))) } else { Ok(()) }
            }

            fn newtype_variant_seed<T: DeserializeSeed<'de>>(
                self,
                seed: T,
            ) -> Result<T::Value, Self::Error> {
                if self.0 {
                    return Err(TestErr(String::from("var-fail")));
                }
                seed.deserialize(ProbeDe::OK)
            }

            fn tuple_variant<V: Visitor<'de>>(
                self,
                len: usize,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                assert_eq!(len, 1);
                if self.0 {
                    return Err(TestErr(String::from("var-fail")));
                }
                visitor.visit_seq(ProbeSeq { has_next: true, fail: false, tag: 2 })
            }

            fn struct_variant<V: Visitor<'de>>(
                self,
                fields: &'static [&'static str],
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                assert_eq!(fields, &["a"]);
                if self.0 {
                    return Err(TestErr(String::from("var-fail")));
                }
                visitor.visit_map(ProbeMap { state: 0, fail: false, fail_value: false, tag: 2 })
            }
        }

        impl<'de> Deserializer<'de> for ProbeDe {
            type Error = TestErr;

            fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_borrowed_str("any")
            }

            fn deserialize_bool<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_bool(true)
            }

            fn deserialize_i8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_i8(-1)
            }

            fn deserialize_i16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_i16(-2)
            }

            fn deserialize_i32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_i32(-3)
            }

            fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_i64(-4)
            }

            fn deserialize_i128<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_i128(-5)
            }

            fn deserialize_u8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_u8(self.u8_tag)
            }

            fn deserialize_u16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_u16(2)
            }

            fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_u32(3)
            }

            fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_u64(4)
            }

            fn deserialize_u128<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_u128(5)
            }

            fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_f32(1.5)
            }

            fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_f64(2.5)
            }

            fn deserialize_char<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_char('z')
            }

            fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_str("s")
            }

            fn deserialize_string<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_string(String::from("owned"))
            }

            fn deserialize_bytes<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_bytes(b"b")
            }

            fn deserialize_byte_buf<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_byte_buf(alloc::vec![9])
            }

            fn deserialize_option<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                if self.human { visitor.visit_some(self) } else { visitor.visit_none() }
            }

            fn deserialize_unit<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_unit()
            }

            fn deserialize_unit_struct<V: Visitor<'de>>(
                self,
                name: &'static str,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                assert_eq!(name, "U");
                visitor.visit_unit()
            }

            fn deserialize_newtype_struct<V: Visitor<'de>>(
                self,
                name: &'static str,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                assert_eq!(name, "N");
                visitor.visit_newtype_struct(self)
            }

            fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_seq(ProbeSeq {
                    has_next: true,
                    fail: self.fail == ProbeFail::Seq,
                    tag: 1,
                })
            }

            fn deserialize_tuple<V: Visitor<'de>>(
                self,
                len: usize,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                assert_eq!(len, 1);
                visitor.visit_seq(ProbeSeq {
                    has_next: true,
                    fail: self.fail == ProbeFail::Seq,
                    tag: 2,
                })
            }

            fn deserialize_tuple_struct<V: Visitor<'de>>(
                self,
                name: &'static str,
                len: usize,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                assert_eq!((name, len), ("T", 1));
                visitor.visit_seq(ProbeSeq {
                    has_next: true,
                    fail: self.fail == ProbeFail::Seq,
                    tag: 3,
                })
            }

            fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
                visitor.visit_map(ProbeMap {
                    state: 0,
                    fail: self.fail == ProbeFail::Map,
                    fail_value: self.fail == ProbeFail::Value,
                    tag: 1,
                })
            }

            fn deserialize_struct<V: Visitor<'de>>(
                self,
                name: &'static str,
                fields: &'static [&'static str],
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                assert_eq!((name, fields), ("S", &["a"][..]));
                visitor.visit_map(ProbeMap {
                    state: 0,
                    fail: self.fail == ProbeFail::Map,
                    fail_value: self.fail == ProbeFail::Value,
                    tag: 2,
                })
            }

            fn deserialize_enum<V: Visitor<'de>>(
                self,
                name: &'static str,
                variants: &'static [&'static str],
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                assert_eq!((name, variants), ("E", &["A"][..]));
                visitor.visit_enum(ProbeEnum {
                    fail: self.fail == ProbeFail::Enum,
                    fail_variant: self.fail == ProbeFail::Variant,
                })
            }

            fn deserialize_identifier<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_borrowed_bytes(b"id")
            }

            fn deserialize_ignored_any<V: Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_unit()
            }

            fn is_human_readable(&self) -> bool {
                self.human
            }
        }

        struct SinkVisitor {
            map_mode: u8,
            variant_mode: u8,
            fail_visit: bool,
        }

        impl SinkVisitor {
            const OK: Self = Self { map_mode: 0, variant_mode: 0, fail_visit: false };
        }

        impl<'de> Visitor<'de> for SinkVisitor {
            type Value = &'static str;

            fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str("sink")
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                if self.fail_visit { Err(E::custom("bad-bool")) } else { Ok("bool") }
            }

            fn visit_i8<E: de::Error>(self, _: i8) -> Result<Self::Value, E> {
                Ok("i8")
            }

            fn visit_i16<E: de::Error>(self, _: i16) -> Result<Self::Value, E> {
                Ok("i16")
            }

            fn visit_i32<E: de::Error>(self, _: i32) -> Result<Self::Value, E> {
                Ok("i32")
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok("i64")
            }

            fn visit_i128<E: de::Error>(self, _: i128) -> Result<Self::Value, E> {
                Ok("i128")
            }

            fn visit_u8<E: de::Error>(self, _: u8) -> Result<Self::Value, E> {
                Ok("u8")
            }

            fn visit_u16<E: de::Error>(self, _: u16) -> Result<Self::Value, E> {
                Ok("u16")
            }

            fn visit_u32<E: de::Error>(self, _: u32) -> Result<Self::Value, E> {
                Ok("u32")
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok("u64")
            }

            fn visit_u128<E: de::Error>(self, _: u128) -> Result<Self::Value, E> {
                Ok("u128")
            }

            fn visit_f32<E: de::Error>(self, _: f32) -> Result<Self::Value, E> {
                Ok("f32")
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok("f64")
            }

            fn visit_char<E: de::Error>(self, _: char) -> Result<Self::Value, E> {
                Ok("char")
            }

            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok("str")
            }

            fn visit_borrowed_str<E: de::Error>(self, _: &'de str) -> Result<Self::Value, E> {
                Ok("bstr")
            }

            fn visit_string<E: de::Error>(self, _: String) -> Result<Self::Value, E> {
                Ok("string")
            }

            fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
                Ok("bytes")
            }

            fn visit_borrowed_bytes<E: de::Error>(self, _: &'de [u8]) -> Result<Self::Value, E> {
                Ok("bbytes")
            }

            fn visit_byte_buf<E: de::Error>(self, _: Vec<u8>) -> Result<Self::Value, E> {
                Ok("bytebuf")
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok("none")
            }

            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                u8::deserialize(d).map(|_| "some")
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok("unit")
            }

            fn visit_newtype_struct<D: Deserializer<'de>>(
                self,
                d: D,
            ) -> Result<Self::Value, D::Error> {
                u8::deserialize(d).map(|_| "newtype")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                assert_eq!(seq.size_hint(), Some(1));
                let tag = seq.next_element_seed(PhantomData::<u8>)?.unwrap();
                assert_eq!(seq.next_element_seed(PhantomData::<u8>).unwrap(), None);
                Ok(match tag {
                    1 => "seq",
                    2 => "tuple",
                    _ => "tuple_struct",
                })
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                assert_eq!(map.size_hint(), Some(1));
                let tag = if self.map_mode == 0 {
                    let key = map.next_key_seed(PhantomData::<u8>)?.unwrap();
                    assert_eq!(map.next_value_seed(PhantomData::<u8>)?, 1);
                    assert_eq!(map.next_key_seed(PhantomData::<u8>).unwrap(), None);
                    key
                } else {
                    let (key, val) =
                        map.next_entry_seed(PhantomData::<u8>, PhantomData::<u8>)?.unwrap();
                    assert_eq!(val, 1);
                    assert_eq!(
                        map.next_entry_seed(PhantomData::<u8>, PhantomData::<u8>).unwrap(),
                        None
                    );
                    key
                };
                Ok(match tag {
                    1 => "map",
                    _ => "struct",
                })
            }

            fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
                let (_tag, variant) = data.variant_seed(PhantomData::<u8>)?;
                match self.variant_mode {
                    0 => {
                        variant.unit_variant()?;
                        Ok("unit_var")
                    }
                    1 => {
                        let _ = variant.newtype_variant_seed(PhantomData::<u8>)?;
                        Ok("newtype_var")
                    }
                    2 => {
                        assert_eq!(variant.tuple_variant(1, SinkVisitor::OK)?, "tuple");
                        Ok("tuple_var")
                    }
                    _ => {
                        assert_eq!(variant.struct_variant(&["a"], SinkVisitor::OK)?, "struct");
                        Ok("struct_var")
                    }
                }
            }
        }

        fn drive_de(
            de: ProbeDe,
            f: impl FnOnce(LabeledDeserializer<'_, '_>) -> Result<&'static str, ErasedError>,
        ) -> Result<&'static str, TestErr> {
            let label = FieldLabel::Single("x");
            let mut slot = DeSlot { de: Some(de), errs: Vec::new() };
            let res = f(LabeledDeserializer { inner: &mut slot, key_out: None });
            slot.finish_result(res, label)
        }

        struct DisplayExpecting<'a, 'de>(VisitorAdapter<'a, 'de>);

        impl fmt::Display for DisplayExpecting<'_, '_> {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                self.0.expecting(f)
            }
        }

        #[test]
        fn forwards_scalar_deserializer_and_visitor_paths() {
            assert!(
                LabeledDeserializer {
                    inner: &mut DeSlot { de: Some(ProbeDe::OK), errs: Vec::new() },
                    key_out: None,
                }
                .is_human_readable()
            );
            assert!(
                !LabeledDeserializer {
                    inner: &mut DeSlot {
                        de: Some(ProbeDe { human: false, ..ProbeDe::OK }),
                        errs: Vec::new(),
                    },
                    key_out: None,
                }
                .is_human_readable()
            );
            assert!(DeSlot::<'_, ProbeDe> { de: None, errs: Vec::new() }.is_human_readable());

            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_any(SinkVisitor::OK)).unwrap(),
                "bstr"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_bool(SinkVisitor::OK)).unwrap(),
                "bool"
            );
            assert_eq!(drive_de(ProbeDe::OK, |d| d.deserialize_i8(SinkVisitor::OK)).unwrap(), "i8");
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_i16(SinkVisitor::OK)).unwrap(),
                "i16"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_i32(SinkVisitor::OK)).unwrap(),
                "i32"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_i64(SinkVisitor::OK)).unwrap(),
                "i64"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_i128(SinkVisitor::OK)).unwrap(),
                "i128"
            );
            assert_eq!(drive_de(ProbeDe::OK, |d| d.deserialize_u8(SinkVisitor::OK)).unwrap(), "u8");
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_u16(SinkVisitor::OK)).unwrap(),
                "u16"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_u32(SinkVisitor::OK)).unwrap(),
                "u32"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_u64(SinkVisitor::OK)).unwrap(),
                "u64"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_u128(SinkVisitor::OK)).unwrap(),
                "u128"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_f32(SinkVisitor::OK)).unwrap(),
                "f32"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_f64(SinkVisitor::OK)).unwrap(),
                "f64"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_char(SinkVisitor::OK)).unwrap(),
                "char"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_str(SinkVisitor::OK)).unwrap(),
                "str"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_string(SinkVisitor::OK)).unwrap(),
                "string"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_bytes(SinkVisitor::OK)).unwrap(),
                "bytes"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_byte_buf(SinkVisitor::OK)).unwrap(),
                "bytebuf"
            );
        }

        #[test]
        fn forwards_compound_deserializer_and_visitor_paths() {
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_option(SinkVisitor::OK)).unwrap(),
                "some"
            );
            assert_eq!(
                drive_de(ProbeDe { human: false, ..ProbeDe::OK }, |d| {
                    d.deserialize_option(SinkVisitor::OK)
                })
                .unwrap(),
                "none"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_unit(SinkVisitor::OK)).unwrap(),
                "unit"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_unit_struct("U", SinkVisitor::OK)).unwrap(),
                "unit"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_newtype_struct("N", SinkVisitor::OK))
                    .unwrap(),
                "newtype"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_seq(SinkVisitor::OK)).unwrap(),
                "seq"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_tuple(1, SinkVisitor::OK)).unwrap(),
                "tuple"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_tuple_struct("T", 1, SinkVisitor::OK))
                    .unwrap(),
                "tuple_struct"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_map(SinkVisitor::OK)).unwrap(),
                "map"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| {
                    d.deserialize_struct(
                        "S",
                        &["a"],
                        SinkVisitor { map_mode: 1, ..SinkVisitor::OK },
                    )
                })
                .unwrap(),
                "struct"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_identifier(SinkVisitor::OK)).unwrap(),
                "bbytes"
            );
            assert_eq!(
                drive_de(ProbeDe::OK, |d| d.deserialize_ignored_any(SinkVisitor::OK)).unwrap(),
                "unit"
            );
        }

        #[test]
        fn forwards_access_and_enum_failure_paths() {
            assert_eq!(
                drive_de(ProbeDe::OK, |d| {
                    d.deserialize_bool(SinkVisitor { fail_visit: true, ..SinkVisitor::OK })
                })
                .unwrap_err()
                .0,
                "field `x`: bad-bool"
            );
            assert_eq!(
                drive_de(ProbeDe { fail: ProbeFail::Seq, ..ProbeDe::OK }, |d| {
                    d.deserialize_seq(SinkVisitor::OK)
                })
                .unwrap_err()
                .0,
                "seq-fail"
            );
            assert_eq!(
                drive_de(ProbeDe { fail: ProbeFail::Map, ..ProbeDe::OK }, |d| {
                    d.deserialize_map(SinkVisitor::OK)
                })
                .unwrap_err()
                .0,
                "map-fail"
            );
            assert_eq!(
                drive_de(ProbeDe { fail: ProbeFail::Value, ..ProbeDe::OK }, |d| {
                    d.deserialize_map(SinkVisitor::OK)
                })
                .unwrap_err()
                .0,
                "val-fail"
            );
            assert_eq!(
                drive_de(ProbeDe { fail: ProbeFail::Map, ..ProbeDe::OK }, |d| {
                    d.deserialize_struct(
                        "S",
                        &["a"],
                        SinkVisitor { map_mode: 1, ..SinkVisitor::OK },
                    )
                })
                .unwrap_err()
                .0,
                "entry-fail"
            );
            for (mode, expected) in
                [(0, "unit_var"), (1, "newtype_var"), (2, "tuple_var"), (3, "struct_var")]
            {
                assert_eq!(
                    drive_de(ProbeDe::OK, |d| {
                        d.deserialize_enum(
                            "E",
                            &["A"],
                            SinkVisitor { variant_mode: mode, ..SinkVisitor::OK },
                        )
                    })
                    .unwrap(),
                    expected
                );
                assert_eq!(
                    drive_de(ProbeDe { fail: ProbeFail::Variant, ..ProbeDe::OK }, |d| {
                        d.deserialize_enum(
                            "E",
                            &["A"],
                            SinkVisitor { variant_mode: mode, ..SinkVisitor::OK },
                        )
                    })
                    .unwrap_err()
                    .0,
                    "var-fail"
                );
            }
            assert_eq!(
                drive_de(ProbeDe { fail: ProbeFail::Enum, ..ProbeDe::OK }, |d| {
                    d.deserialize_enum("E", &["A"], SinkVisitor::OK)
                })
                .unwrap_err()
                .0,
                "enum-fail"
            );
        }

        #[test]
        fn formats_errors_and_guards_consumed_slots() {
            let label = FieldLabel::Single("x");
            let mut erased = None;
            let mut vslot = VisitorSlot { visitor: Some(SinkVisitor::OK), out: None };
            assert_eq!(
                format!(
                    "{}",
                    DisplayExpecting(VisitorAdapter {
                        visitor: &mut vslot,
                        erased: &mut erased,
                        key_out: None,
                    })
                ),
                "sink"
            );
            let mut empty_vslot = VisitorSlot::<SinkVisitor> { visitor: None, out: None };
            assert_eq!(
                format!(
                    "{}",
                    DisplayExpecting(VisitorAdapter {
                        visitor: &mut empty_vslot,
                        erased: &mut erased,
                        key_out: None,
                    })
                ),
                "consumed visitor"
            );
            assert!(empty_vslot.visit(VisitVal::Unit).is_err());

            let mut empty_de: DeSlot<'_, ProbeDe> = DeSlot { de: None, errs: Vec::new() };
            assert!(empty_de.run(DeReq::Unit, &mut vslot, None).is_err());
            let mut empty_seed = SeedSlot::<PhantomData<u8>> { seed: None, out: None };
            assert!(empty_seed.run(&mut empty_de).is_err());
            let mut fail_seed = SeedSlot { seed: Some(PhantomData::<u8>), out: None };
            assert!(fail_seed.run(&mut empty_de).is_err());
            let mut empty_enum: EnumSlot<'_, ProbeEnum> =
                EnumSlot { access: None, variant: None, errs: Vec::new() };
            assert!(empty_enum.variant_seed(&mut empty_seed).is_err());
            assert!(empty_enum.run_variant(VariantReq::Unit).is_err());
            assert!(take_slot::<u8>(&mut None, "slot").is_err());
            assert!(take_pair::<u8, u8>(&mut None, &mut None).is_err());
            assert!(take_pair::<u8, u8>(&mut Some(1), &mut None).is_err());

            let mut stored_errs = alloc::vec![Some(TestErr(String::from("raw")))];
            let stored = ErasedError::Stored { idx: 0, msg: String::from("raw cause") };
            assert_eq!(format!("{stored}"), "raw cause");
            assert_eq!(stored.into_error(&mut stored_errs, label).0, "raw");
            assert_eq!(
                ErasedError::Stored { idx: 0, msg: String::from("raw cause") }
                    .into_error(&mut [] as &mut [Option<TestErr>], label)
                    .0,
                "raw cause"
            );
            let custom_err = ErasedError::custom("bad");
            assert_eq!(format!("{custom_err}"), "bad");
            assert_eq!(
                custom_err.into_error(&mut [] as &mut [Option<TestErr>], label).0,
                "field `x`: bad"
            );

            let internal_err = take_slot::<u8>(&mut None, "slot already consumed").unwrap_err();
            assert_eq!(format!("{internal_err}"), "slot already consumed");
            assert_eq!(
                internal_err.into_error(&mut [] as &mut [Option<TestErr>], label).0,
                "slot already consumed"
            );

            assert!(probe_erased::<ErasedError>());
            assert!(!probe_erased::<TestErr>());
            assert!(has_erased_probe(&ErasedError::custom(ErasedProbe)));
            assert!(!has_erased_probe(&"short"));
            assert!(!has_erased_probe(&"longer than twenty four bytes of text"));
            assert!(!is_erased_error_by_name(core::any::type_name::<ErasedError>(), || false));
            assert!(!is_labeled_deserializer_by_name(
                core::any::type_name::<LabeledDeserializer<'static, 'static>>(),
                core::any::type_name::<TestErr>(),
                || false,
            ));
            assert!(is_custom_erased(&ErasedError::custom("bad")));
            assert!(!is_custom_erased(&ErasedError::Stored { idx: 0, msg: String::from("raw") }));
            assert!(!is_custom_erased(&ErasedError::Internal("internal")));
            assert!(is_custom_erased(&ErasedError::invalid_length(0, &"2")));

            assert_eq!(
                ErasedError::unknown_field("y", &["a"])
                    .into_error(&mut [] as &mut [Option<TestErr>], label)
                    .0,
                "field `x`: unknown field `y`, expected `a`"
            );
            assert_eq!(
                ErasedError::missing_field("\0__verin_erased_probe__")
                    .into_error(&mut [] as &mut [Option<TestErr>], label)
                    .0,
                "field `x`: missing field `\0__verin_erased_probe__`"
            );
            assert_eq!(
                ErasedError::duplicate_field("a")
                    .into_error(&mut [] as &mut [Option<TestErr>], label)
                    .0,
                "field `x`: duplicate field `a`"
            );
        }

        #[test]
        fn bounds_oversized_unknown_field_and_variant_names() {
            let label = FieldLabel::Single("x");
            let huge_name = "k".repeat(1000);
            let want_prefix = "k".repeat(MAX_UNEXPECTED_BYTES - 3);
            assert_eq!(
                ErasedError::unknown_field(&huge_name, &["a"])
                    .into_error(&mut [] as &mut [Option<TestErr>], label)
                    .0,
                format!("field `x`: unknown field `{want_prefix}...`, expected `a`")
            );
            assert_eq!(
                ErasedError::unknown_variant(&huge_name, &["A"])
                    .into_error(&mut [] as &mut [Option<TestErr>], label)
                    .0,
                format!("field `x`: unknown variant `{want_prefix}...`, expected `A`")
            );
        }

        #[test]
        fn dispatches_direct_flat_and_wrapped_labeled_paths() {
            struct FlatErasedDe(u8);
            impl<'de> Deserializer<'de> for FlatErasedDe {
                type Error = ErasedError;
                fn deserialize_any<V: Visitor<'de>>(
                    self,
                    visitor: V,
                ) -> Result<V::Value, ErasedError> {
                    match self.0 {
                        0 => visitor.visit_u8(9),
                        1 => Err(ErasedError::custom("flat-custom")),
                        _ => Err(ErasedError::Stored { idx: 0, msg: String::from("flat-raw") }),
                    }
                }
                serde::forward_to_deserialize_any! {
                    bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                    bytes byte_buf option unit unit_struct newtype_struct seq tuple
                    tuple_struct map struct enum identifier ignored_any
                }
            }

            assert_eq!(select_by_bool(true, 1u8, 2), 1);
            assert_eq!(select_by_bool(false, 1u8, 2), 2);
            assert_eq!(select_label_dispatch(LabelDispatch::DirectLabeled, 1u8, 2, 3), 1);
            assert_eq!(select_label_dispatch(LabelDispatch::FlatErased, 1u8, 2, 3), 2);
            assert_eq!(select_label_dispatch(LabelDispatch::Wrapped, 1u8, 2, 3), 3);
            assert_eq!(select_newtype_kind(NewtypeKind::NestedLabel, 1u8, 2, 3, 4), 1);
            assert_eq!(select_newtype_kind(NewtypeKind::NestedStructural, 1u8, 2, 3, 4), 2);
            assert_eq!(select_newtype_kind(NewtypeKind::NestedKeyCapture, 1u8, 2, 3, 4), 3);
            assert_eq!(select_newtype_kind(NewtypeKind::Normal, 1u8, 2, 3, 4), 4);

            let label = FieldLabel::Single("x");
            assert_eq!(deserialize_with_label::<u8, _>(FlatErasedDe(0), label).unwrap(), 9);
            assert_eq!(
                format!("{}", deserialize_with_label::<u8, _>(FlatErasedDe(1), label).unwrap_err()),
                "field `x`: flat-custom"
            );
            assert_eq!(
                format!("{}", deserialize_with_label::<u8, _>(FlatErasedDe(2), label).unwrap_err()),
                "flat-raw"
            );
        }

        #[test]
        fn classifies_structural_custom_kinds_without_eager_formatting() {
            let prefix = "field `p`: ";
            assert_eq!(
                format!("{}", ErasedError::custom("domain bad").prepend_structural_prefix(prefix)),
                "domain bad"
            );
            assert_eq!(
                format!(
                    "{}",
                    ErasedError::custom("invalid type: bad").prepend_structural_prefix(prefix)
                ),
                "field `p`: invalid type: bad"
            );
            assert_eq!(
                format!(
                    "{}",
                    ErasedError::invalid_type(Unexpected::Bool(true), &"u8")
                        .prepend_structural_prefix(prefix)
                ),
                "field `p`: invalid type: boolean `true`, expected u8"
            );
            assert_eq!(
                format!(
                    "{}",
                    ErasedError::invalid_value(Unexpected::Bool(false), &"u8")
                        .prepend_structural_prefix(prefix)
                ),
                "field `p`: invalid value: boolean `false`, expected u8"
            );
            assert_eq!(
                format!(
                    "{}",
                    ErasedError::invalid_length(0, &"2").prepend_structural_prefix(prefix)
                ),
                "field `p`: invalid length 0, expected 2"
            );
            assert_eq!(
                format!(
                    "{}",
                    ErasedError::unknown_variant("z", &["a"]).prepend_structural_prefix(prefix)
                ),
                "field `p`: unknown variant `z`, expected `a`"
            );
            assert_eq!(
                format!(
                    "{}",
                    ErasedError::unknown_field("z", &["a"]).prepend_structural_prefix(prefix)
                ),
                "field `p`: unknown field `z`, expected `a`"
            );
            assert_eq!(
                format!("{}", ErasedError::missing_field("a").prepend_structural_prefix(prefix)),
                "field `p`: missing field `a`"
            );
            assert_eq!(
                format!("{}", ErasedError::duplicate_field("a").prepend_structural_prefix(prefix)),
                "field `p`: duplicate field `a`"
            );
            assert_eq!(
                format!(
                    "{}",
                    ErasedError::Stored { idx: 0, msg: String::from("raw") }
                        .prepend_structural_prefix(prefix)
                ),
                "raw"
            );
        }

        #[test]
        fn defers_nested_structural_prefixes_without_eager_native_formatting() {
            type Port = Refined<u16, AtLeast<1>>;
            struct LabeledLeafU16;
            impl<'de> Deserialize<'de> for LabeledLeafU16 {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    u16::deserialize_labeled(d, FieldLabel::Single("inner")).map(|_| Self)
                }
            }
            struct LabeledRefinedPort;
            impl<'de> Deserialize<'de> for LabeledRefinedPort {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    Port::deserialize_labeled(d, FieldLabel::Single("port")).map(|_| Self)
                }
            }
            struct LabeledVecU16;
            impl<'de> Deserialize<'de> for LabeledVecU16 {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    Vec::<u16>::deserialize_labeled(d, FieldLabel::Single("items")).map(|_| Self)
                }
            }
            struct AlreadyLabeledInner;
            impl<'de> Deserialize<'de> for AlreadyLabeledInner {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    struct DeepSeed;
                    impl<'de> DeserializeSeed<'de> for DeepSeed {
                        type Value = u16;
                        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<u16, D::Error> {
                            u16::deserialize_labeled(d, FieldLabel::Single("deep"))
                        }
                    }
                    deserialize_seed_prefixing_structural(d, DeepSeed, FieldLabel::Single("mid"))
                        .map(|_| Self)
                }
            }

            let outer = FieldLabel::Single("outer");
            assert_eq!(
                deserialize_seed_prefixing_structural(
                    serde_json::json!(9u16),
                    PhantomData::<u16>,
                    FieldLabel::None,
                )
                .unwrap(),
                9
            );

            let mut float_de =
                serde_json::Deserializer::from_str("44444444444444444444444444444444");
            let leaf_float =
                deserialize_with_label::<LabeledLeafU16, _>(&mut float_de, outer).err().unwrap();
            assert_eq!(
                format!("{leaf_float}"),
                "field `outer`: field `inner`: invalid type: floating point `4.444444444444445e+31`, expected u16"
            );

            let mut refined_float_de =
                serde_json::Deserializer::from_str("44444444444444444444444444444444");
            let refined_float =
                deserialize_with_label::<LabeledRefinedPort, _>(&mut refined_float_de, outer)
                    .err()
                    .unwrap();
            assert_eq!(
                format!("{refined_float}"),
                "field `outer`: field `port`: invalid type: floating point `4.444444444444445e+31`, expected u16"
            );

            let mut refined_domain_de = serde_json::Deserializer::from_str("0");
            let refined_domain =
                deserialize_with_label::<LabeledRefinedPort, _>(&mut refined_domain_de, outer)
                    .err()
                    .unwrap();
            assert_eq!(
                format!("{refined_domain}"),
                "field `outer`: field `port`: value 0 is below the allowed minimum"
            );

            let mut vec_null_de = serde_json::Deserializer::from_str("null");
            let vec_null =
                deserialize_with_label::<LabeledVecU16, _>(&mut vec_null_de, outer).err().unwrap();
            assert_eq!(
                format!("{vec_null}"),
                "field `outer`: field `items`: invalid type: null, expected a sequence at line 1 column 4"
            );

            let mut already_labeled_de =
                serde_json::Deserializer::from_str("44444444444444444444444444444444");
            let already_labeled =
                deserialize_with_label::<AlreadyLabeledInner, _>(&mut already_labeled_de, outer)
                    .err()
                    .unwrap();
            assert_eq!(
                format!("{already_labeled}"),
                "field `outer`: field `deep`: invalid type: floating point `4.444444444444445e+31`, expected u16"
            );

            let mut syntax_de = serde_json::Deserializer::from_str("!");
            let syntax_err =
                deserialize_with_label::<LabeledLeafU16, _>(&mut syntax_de, outer).err().unwrap();
            assert!(syntax_err.is_syntax());
            assert!(!format!("{syntax_err}").contains("field `"));
        }

        #[derive(Debug, PartialEq, Eq)]
        struct MiniModel(u8);
        struct MiniVisitor<'a>(FieldLabel<'a>);
        impl Visitor<'_> for MiniVisitor<'_> {
            type Value = MiniModel;
            fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str("mini model")
            }
            fn visit_u8<E: de::Error>(self, v: u8) -> Result<Self::Value, E> {
                match v {
                    0 => Ok(MiniModel(0)),
                    1 => Err(self.0.unknown_field("extra", &["ok"])),
                    2 => Err(self.0.missing_field("ok")),
                    _ => Err(self.0.duplicate_field("ok")),
                }
            }
        }
        impl<'de> DeserializeSeed<'de> for MiniVisitor<'_> {
            type Value = MiniModel;
            fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                d.deserialize_u8(self)
            }
        }
        impl<'de> Deserialize<'de> for MiniModel {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                deserialize_labeled_struct(
                    d,
                    FieldLabel::None,
                    "MiniModel",
                    &["ok"],
                    MiniVisitor(FieldLabel::None),
                )
            }
        }
        struct NestedStructCall;
        impl<'de> Deserialize<'de> for NestedStructCall {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let label = FieldLabel::Single("child");
                deserialize_labeled_struct(d, label, "MiniModel", &["ok"], MiniVisitor(label))
                    .map(|_| Self)
            }
        }
        struct NestedSeedCall;
        impl<'de> Deserialize<'de> for NestedSeedCall {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let label = FieldLabel::Single("scores");
                deserialize_seed_deferring_label(
                    d,
                    label,
                    MiniVisitor(FieldLabel::None),
                    MiniVisitor(label),
                )
                .map(|_| Self)
            }
        }

        #[test]
        fn defers_nested_struct_and_seed_field_errors_without_flattening() {
            let u8_de = serde::de::value::U8Deserializer::<FormatErr>::new;
            let (outer, child) = (FieldLabel::Single("outer"), FieldLabel::Single("child"));
            assert_eq!(
                deserialize_labeled_struct(
                    u8_de(0),
                    FieldLabel::None,
                    "MiniModel",
                    &["ok"],
                    MiniVisitor(FieldLabel::None),
                )
                .unwrap(),
                MiniModel(0)
            );
            assert_eq!(
                deserialize_seed_deferring_label(
                    u8_de(0),
                    FieldLabel::None,
                    MiniVisitor(FieldLabel::None),
                    MiniVisitor(FieldLabel::None),
                )
                .unwrap(),
                MiniModel(0)
            );
            assert_eq!(
                deserialize_labeled_struct(
                    u8_de(1),
                    child,
                    "MiniModel",
                    &["ok"],
                    MiniVisitor(child)
                )
                .unwrap_err()
                .0,
                "field `child`: fmt-field(extra, [\"ok\"])"
            );
            assert_eq!(
                deserialize_seed_deferring_label(
                    u8_de(2),
                    child,
                    MiniVisitor(FieldLabel::None),
                    MiniVisitor(child),
                )
                .unwrap_err()
                .0,
                "field `child`: fmt-missing(ok)"
            );
            assert!(deserialize_with_label::<NestedStructCall, _>(u8_de(0), outer).is_ok());
            assert!(deserialize_with_label::<NestedSeedCall, _>(u8_de(0), outer).is_ok());
            for (code, suffix) in
                [(1u8, "fmt-field(extra, [\"ok\"])"), (2, "fmt-missing(ok)"), (3, "fmt-dup(ok)")]
            {
                assert_eq!(
                    deserialize_with_label::<NestedStructCall, _>(u8_de(code), outer)
                        .err()
                        .unwrap()
                        .0,
                    format!("field `outer`: field `child`: {suffix}")
                );
                assert_eq!(
                    deserialize_with_label::<NestedSeedCall, _>(u8_de(code), outer)
                        .err()
                        .unwrap()
                        .0,
                    format!("field `outer`: field `scores`: {suffix}")
                );
            }
            let type_err = deserialize_with_label::<NestedStructCall, _>(
                serde::de::value::BoolDeserializer::<FormatErr>::new(true),
                outer,
            )
            .err()
            .unwrap();
            assert_eq!(
                type_err.0,
                "field `outer`: field `child`: fmt-type(boolean `true`, mini model)"
            );
        }

        #[test]
        fn preserves_native_error_variants() {
            let label = FieldLabel::Single("x");
            let mut out_erased = None;
            assert_eq!(
                finish_inner::<TestErr>(
                    Err(ErasedError::Stored { idx: 0, msg: String::from("fallback") }),
                    &mut [],
                    &mut out_erased,
                    TAG_PRIMARY,
                )
                .unwrap_err()
                .0,
                "fallback"
            );
            assert_eq!(
                finish_inner::<TestErr>(
                    Err(ErasedError::Internal("internal")),
                    &mut [],
                    &mut out_erased,
                    TAG_PRIMARY,
                )
                .unwrap_err()
                .0,
                "internal"
            );
            // A recovering SeqAccess/MapAccess that turns a seed error into Ok must ignore any
            // stashed Custom error so a subsequent native error is not swallowed.
            let mut slot_errs = Vec::new();
            assert_eq!(
                finish_erased::<u8, TestErr>(
                    Ok(1),
                    &mut slot_errs,
                    Some(ErasedError::custom("stale")),
                    None,
                )
                .unwrap(),
                1
            );
            let native_after = finish_erased::<u8, TestErr>(
                Err(TestErr(String::from("real"))),
                &mut slot_errs,
                Some(ErasedError::custom("stale")),
                None,
            )
            .unwrap_err();
            assert_eq!(native_after.into_error(&mut slot_errs, label).0, "real");
            let data_err = store_and_erase(
                TestErr(String::from("invalid type: string \"x\", expected u8")),
                &mut slot_errs,
            );
            assert_eq!(
                data_err.into_error(&mut slot_errs, label).0,
                "field `x`: invalid type: string \"x\", expected u8"
            );
            let err = ErasedError::invalid_type(Unexpected::Bool(true), &"u8");
            assert_eq!(format!("{err}"), "invalid type: boolean `true`, expected u8");
            assert_eq!(format!("{err:#}"), format!("{err}"));
            assert_eq!(format!("{err:?}"), "Custom(\"invalid type: boolean `true`, expected u8\")");
            assert_eq!(
                err.into_error(&mut [] as &mut [Option<TestErr>], label).0,
                "field `x`: invalid type: boolean `true`, expected u8"
            );
        }

        struct FormatErr(String);
        impl fmt::Debug for FormatErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl fmt::Display for FormatErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl core::error::Error for FormatErr {}
        impl de::Error for FormatErr {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(format!("{msg}"))
            }
            fn invalid_type(unexp: Unexpected<'_>, exp: &dyn Expected) -> Self {
                match unexp {
                    Unexpected::Bytes(b) => Self(format!("fmt-type(bytes({b:?}), {exp})")),
                    other => Self(format!("fmt-type({other}, {exp})")),
                }
            }
            fn invalid_value(unexp: Unexpected<'_>, exp: &dyn Expected) -> Self {
                Self(format!("fmt-value({unexp}, {exp})"))
            }
            fn invalid_length(len: usize, exp: &dyn Expected) -> Self {
                Self(format!("fmt-len({len}, {exp})"))
            }
            fn unknown_variant(variant: &str, expected: &'static [&'static str]) -> Self {
                Self(format!("fmt-var({variant}, {expected:?})"))
            }
            fn unknown_field(field: &str, expected: &'static [&'static str]) -> Self {
                Self(format!("fmt-field({field}, {expected:?})"))
            }
            fn missing_field(field: &'static str) -> Self {
                Self(format!("fmt-missing({field})"))
            }
            fn duplicate_field(field: &'static str) -> Self {
                Self(format!("fmt-dup({field})"))
            }
        }

        struct WrapErr(String);
        impl fmt::Debug for WrapErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "Wrap({})", self.0)
            }
        }
        impl fmt::Display for WrapErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "Wrap({})", self.0)
            }
        }
        impl core::error::Error for WrapErr {}
        impl de::Error for WrapErr {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(format!("{msg}"))
            }
            fn invalid_type(unexp: Unexpected<'_>, exp: &dyn Expected) -> Self {
                Self(format!("raw-type({unexp}, {exp})"))
            }
        }

        #[test]
        fn delegates_structured_serde_errors_to_underlying_format() {
            let outer = FieldLabel::Single("x");
            assert_eq!(format!("{:?}", FormatErr(String::from("dbg"))), "dbg");

            let cases = [
                (Unexpected::Bool(true), "boolean `true`", "boolean `true`"),
                (Unexpected::Bool(false), "boolean `false`", "boolean `false`"),
                (Unexpected::Unsigned(7), "integer `7`", "integer `7`"),
                (Unexpected::Signed(-3), "integer `-3`", "integer `-3`"),
                (Unexpected::Float(1.5), "floating point `1.5`", "floating point `1.5`"),
                (Unexpected::Char('a'), "character `a`", "character `a`"),
                (Unexpected::Str("hi"), "string \"hi\"", "string \"hi\""),
                (Unexpected::Bytes(b"ab"), "byte array", "bytes([97, 98])"),
                (Unexpected::Unit, "unit value", "unit value"),
                (Unexpected::Option, "Option value", "Option value"),
                (Unexpected::NewtypeStruct, "newtype struct", "newtype struct"),
                (Unexpected::Seq, "sequence", "sequence"),
                (Unexpected::Map, "map", "map"),
                (Unexpected::Enum, "enum", "enum"),
                (Unexpected::UnitVariant, "unit variant", "unit variant"),
                (Unexpected::NewtypeVariant, "newtype variant", "newtype variant"),
                (Unexpected::TupleVariant, "tuple variant", "tuple variant"),
                (Unexpected::StructVariant, "struct variant", "struct variant"),
                (Unexpected::Other("custom"), "custom", "custom"),
            ];
            for (unexp, native_rendered, fmt_rendered) in cases {
                let err = ErasedError::invalid_type(unexp, &"u8");
                assert_eq!(
                    format!("{err}"),
                    format!("invalid type: {native_rendered}, expected u8")
                );
                assert_eq!(format!("{err:#}"), format!("{err}"));
                let delegated = err.into_error(&mut [] as &mut [Option<FormatErr>], outer);
                assert_eq!(delegated.0, format!("field `x`: fmt-type({fmt_rendered}, u8)"));
            }

            let unlabeled_fmt = ErasedError::invalid_type(Unexpected::Unit, &"u16")
                .into_error(&mut [] as &mut [Option<FormatErr>], FieldLabel::None);
            assert_eq!(unlabeled_fmt.0, "fmt-type(unit value, u16)");
            let deferred_unlabeled_fmt = ErasedError::invalid_type(Unexpected::Unit, &"u16")
                .prepend_prefix("field `inner`: ")
                .into_error(&mut [] as &mut [Option<FormatErr>], FieldLabel::None);
            assert_eq!(deferred_unlabeled_fmt.0, "field `inner`: fmt-type(unit value, u16)");

            let structured = [
                (ErasedError::custom("domain bad"), "field `x`: domain bad"),
                (
                    ErasedError::invalid_type(Unexpected::Unit, &"u16"),
                    "field `x`: fmt-type(unit value, u16)",
                ),
                (
                    ErasedError::invalid_value(Unexpected::Unsigned(0), &"nonzero"),
                    "field `x`: fmt-value(integer `0`, nonzero)",
                ),
                (ErasedError::invalid_length(1, &"2"), "field `x`: fmt-len(1, 2)"),
                (ErasedError::unknown_variant("Z", &["A"]), "field `x`: fmt-var(Z, [\"A\"])"),
                (ErasedError::unknown_field("y", &["a"]), "field `x`: fmt-field(y, [\"a\"])"),
                (ErasedError::missing_field("a"), "field `x`: fmt-missing(a)"),
                (ErasedError::duplicate_field("a"), "field `x`: fmt-dup(a)"),
            ];
            for (err, expected) in structured {
                assert_eq!(format!("{err:#}"), format!("{err}"));
                let mut out = None;
                let tag_err = finish_inner::<FormatErr>(Err(err), &mut [], &mut out, TAG_PRIMARY)
                    .unwrap_err();
                assert_eq!(find_custom_tag(&tag_err), Some(TAG_PRIMARY));
                let materialized =
                    out.unwrap().into_error(&mut [] as &mut [Option<FormatErr>], outer);
                assert_eq!(materialized.0, expected);
            }
        }

        #[test]
        fn delegates_structured_serde_errors_across_nested_labels() {
            // Directly nested labeled boundaries at depth 2 and depth 3 preserve every
            // structured Serde error kind verbatim until the outermost concrete format renders it.
            struct FormatDe(u8);
            impl<'de> Deserializer<'de> for FormatDe {
                type Error = FormatErr;
                fn deserialize_any<V: Visitor<'de>>(
                    self,
                    visitor: V,
                ) -> Result<V::Value, FormatErr> {
                    visitor.visit_u8(self.0)
                }
                serde::forward_to_deserialize_any! {
                    bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                    bytes byte_buf option unit unit_struct newtype_struct seq tuple
                    tuple_struct map struct enum identifier ignored_any
                }
            }

            struct EmitKind;
            impl<'de> Deserialize<'de> for EmitKind {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    let kind = u8::deserialize(d).unwrap();
                    Err(match kind {
                        0 => D::Error::custom("domain bad"),
                        1 => D::Error::invalid_type(Unexpected::Bytes(b"ab"), &"u16"),
                        2 => D::Error::invalid_value(Unexpected::Unsigned(0), &"nonzero"),
                        3 => D::Error::invalid_length(1, &"2"),
                        4 => D::Error::unknown_variant("Z", &["A"]),
                        5 => D::Error::unknown_field("y", &["a"]),
                        6 => D::Error::missing_field("a"),
                        _ => D::Error::duplicate_field("a"),
                    })
                }
            }

            struct Depth2;
            impl<'de> Deserialize<'de> for Depth2 {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_with_label::<EmitKind, _>(d, FieldLabel::Single("inner"))
                        .map(|_| Self)
                }
            }

            struct Depth3;
            impl<'de> Deserialize<'de> for Depth3 {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_with_label::<Depth2, _>(d, FieldLabel::Single("middle"))
                        .map(|_| Self)
                }
            }

            let nested_cases = [
                (0u8, "domain bad"),
                (1, "fmt-type(bytes([97, 98]), u16)"),
                (2, "fmt-value(integer `0`, nonzero)"),
                (3, "fmt-len(1, 2)"),
                (4, "fmt-var(Z, [\"A\"])"),
                (5, "fmt-field(y, [\"a\"])"),
                (6, "fmt-missing(a)"),
                (7, "fmt-dup(a)"),
            ];
            for (kind, rendered) in nested_cases {
                let err2 = deserialize_with_label::<Depth2, _>(
                    FormatDe(kind),
                    FieldLabel::Single("outer"),
                )
                .err()
                .unwrap();
                assert_eq!(err2.0, format!("field `outer`: field `inner`: {rendered}"));

                let err3 = deserialize_with_label::<Depth3, _>(
                    FormatDe(kind),
                    FieldLabel::Single("outer"),
                )
                .err()
                .unwrap();
                assert_eq!(
                    err3.0,
                    format!("field `outer`: field `middle`: field `inner`: {rendered}")
                );
            }
        }

        #[test]
        fn bounds_oversized_unexpected_payloads_without_copying() {
            struct CappedStrLeaf;
            impl<'de> Deserialize<'de> for CappedStrLeaf {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_capped_string_with_label(d, StrCap::Bytes(4), FieldLabel::None)
                        .map(|_| Self)
                }
            }

            let outer = FieldLabel::Single("x");
            let big_bytes = alloc::vec![0xffu8; MAX_UNEXPECTED_BYTES + 1];
            let big_str = "a".repeat(MAX_UNEXPECTED_BYTES + 1);

            let bytes_err = ErasedError::invalid_type(Unexpected::Bytes(&big_bytes), &"u8")
                .into_error(&mut [] as &mut [Option<FormatErr>], outer);
            assert_eq!(bytes_err.0, "field `x`: fmt-type(byte array, u8)");

            let str_err = ErasedError::invalid_type(Unexpected::Str(&big_str), &"u8")
                .into_error(&mut [] as &mut [Option<FormatErr>], outer);
            assert_eq!(str_err.0, "field `x`: fmt-type(string, u8)");

            let other_err = ErasedError::invalid_type(Unexpected::Other(&big_str), &"u8")
                .into_error(&mut [] as &mut [Option<FormatErr>], outer);
            assert_eq!(other_err.0, "field `x`: fmt-type(value, u8)");

            // Oversized invalid UTF-8 bytes rejected by `CappedStringVisitor::visit_bytes`
            // fall back to `Other("byte array")` without copying the rejected slice.
            assert!(
                deserialize_with_label::<CappedStrLeaf, _>(
                    serde::de::value::StrDeserializer::<FormatErr>::new("ok"),
                    outer,
                )
                .is_ok()
            );
            let invalid_utf8_err = deserialize_with_label::<CappedStrLeaf, _>(
                serde::de::value::BytesDeserializer::<FormatErr>::new(&big_bytes),
                outer,
            )
            .err()
            .unwrap();
            assert_eq!(
                invalid_utf8_err.0,
                "field `x`: fmt-value(byte array, a bounded UTF-8 string)"
            );
        }

        #[test]
        fn avoids_double_wrapping_decorated_format_errors() {
            struct WrapSeqDe;
            impl<'de> Deserializer<'de> for WrapSeqDe {
                type Error = WrapErr;
                fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, WrapErr> {
                    struct OneSeq;
                    impl<'de> SeqAccess<'de> for OneSeq {
                        type Error = WrapErr;
                        fn next_element_seed<T: DeserializeSeed<'de>>(
                            &mut self,
                            seed: T,
                        ) -> Result<Option<T::Value>, WrapErr> {
                            seed.deserialize(serde::de::value::BoolDeserializer::<WrapErr>::new(
                                true,
                            ))
                            .map(Some)
                        }
                    }
                    visitor.visit_seq(OneSeq)
                }
                serde::forward_to_deserialize_any! {
                    bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                    bytes byte_buf option unit unit_struct newtype_struct seq tuple
                    tuple_struct map struct enum identifier ignored_any
                }
            }

            struct NestedWrap;
            impl<'de> Deserialize<'de> for NestedWrap {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_with_label::<Vec<u8>, _>(d, FieldLabel::Single("inner"))
                        .map(|_| Self)
                }
            }

            let outer = FieldLabel::Single("x");
            assert_eq!(format!("{:?}", WrapErr(String::from("dbg"))), "Wrap(dbg)");

            let unlabeled = ErasedError::invalid_type(Unexpected::Bool(true), &"u8")
                .into_error(&mut [] as &mut [Option<WrapErr>], FieldLabel::None);
            assert_eq!(format!("{unlabeled}"), "Wrap(raw-type(boolean `true`, u8))");
            let deferred_unlabeled = ErasedError::invalid_type(Unexpected::Bool(true), &"u8")
                .prepend_prefix("field `inner`: ")
                .into_error(&mut [] as &mut [Option<WrapErr>], FieldLabel::None);
            assert_eq!(
                format!("{deferred_unlabeled}"),
                "Wrap(field `inner`: invalid type: boolean `true`, expected u8)"
            );
            let deep_wrap =
                deserialize_with_label::<NestedWrap, _>(WrapSeqDe, outer).err().unwrap();
            assert_eq!(
                format!("{deep_wrap}"),
                "Wrap(field `x`: field `inner`: invalid type: boolean `true`, expected u8)"
            );

            let mut out = None;
            let tag_err = finish_inner::<WrapErr>(
                Err(ErasedError::custom("bad")),
                &mut [],
                &mut out,
                TAG_PRIMARY,
            )
            .unwrap_err();
            assert_eq!(find_custom_tag(&tag_err), Some(TAG_PRIMARY));
            let custom_wrap = out.unwrap().into_error(&mut [] as &mut [Option<WrapErr>], outer);
            assert_eq!(format!("{custom_wrap}"), "Wrap(field `x`: bad)");

            let nested_err = deserialize_with_label::<Vec<u8>, _>(WrapSeqDe, outer).unwrap_err();
            assert_eq!(
                format!("{nested_err}"),
                "Wrap(field `x`: invalid type: boolean `true`, expected u8)"
            );

            let nl_err = ErasedError::invalid_type(Unexpected::Bool(true), &"u8")
                .into_error(&mut [] as &mut [Option<NewlineErr>], outer);
            assert_eq!(
                format!("{nl_err}"),
                "field `x`: invalid type: boolean `true`, expected u8\n"
            );
        }

        #[test]
        fn preserves_serde_json_float_and_null_error_formatting() {
            struct AnyReject;
            impl<'de> Deserialize<'de> for AnyReject {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    struct V;
                    impl Visitor<'_> for V {
                        type Value = AnyReject;
                        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                            f.write_str("a record")
                        }
                    }
                    d.deserialize_any(V)
                }
            }
            struct InnerU16;
            impl<'de> Deserialize<'de> for InnerU16 {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_with_label::<u16, _>(d, FieldLabel::Single("inner")).map(|_| Self)
                }
            }
            struct MiddleU16;
            impl<'de> Deserialize<'de> for MiddleU16 {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_with_label::<InnerU16, _>(d, FieldLabel::Single("middle"))
                        .map(|_| Self)
                }
            }
            struct InnerNull;
            impl<'de> Deserialize<'de> for InnerNull {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_with_label::<AnyReject, _>(d, FieldLabel::Single("inner"))
                        .map(|_| Self)
                }
            }
            struct MiddleNull;
            impl<'de> Deserialize<'de> for MiddleNull {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_with_label::<InnerNull, _>(d, FieldLabel::Single("middle"))
                        .map(|_| Self)
                }
            }

            let outer = FieldLabel::Single("outer");
            let mut float_de =
                serde_json::Deserializer::from_str("44444444444444444444444444444444");
            let float_err = deserialize_with_label::<u16, _>(&mut float_de, outer).unwrap_err();
            assert_eq!(
                format!("{float_err}"),
                "field `outer`: invalid type: floating point `4.444444444444445e+31`, expected u16"
            );

            let mut null_de = serde_json::Deserializer::from_str("null");
            let null_err =
                deserialize_with_label::<AnyReject, _>(&mut null_de, outer).err().unwrap();
            assert_eq!(
                format!("{null_err}"),
                "field `outer`: invalid type: null, expected a record"
            );

            let mut nested_float_de =
                serde_json::Deserializer::from_str("44444444444444444444444444444444");
            let nested_float =
                deserialize_with_label::<InnerU16, _>(&mut nested_float_de, outer).err().unwrap();
            assert_eq!(
                format!("{nested_float}"),
                "field `outer`: field `inner`: invalid type: floating point `4.444444444444445e+31`, expected u16"
            );

            let mut deep_float_de =
                serde_json::Deserializer::from_str("44444444444444444444444444444444");
            let deep_float =
                deserialize_with_label::<MiddleU16, _>(&mut deep_float_de, outer).err().unwrap();
            assert_eq!(
                format!("{deep_float}"),
                "field `outer`: field `middle`: field `inner`: invalid type: floating point `4.444444444444445e+31`, expected u16"
            );

            let mut nested_null_de = serde_json::Deserializer::from_str("null");
            let nested_null =
                deserialize_with_label::<InnerNull, _>(&mut nested_null_de, outer).err().unwrap();
            assert_eq!(
                format!("{nested_null}"),
                "field `outer`: field `inner`: invalid type: null, expected a record"
            );

            let mut deep_null_de = serde_json::Deserializer::from_str("null");
            let deep_null =
                deserialize_with_label::<MiddleNull, _>(&mut deep_null_de, outer).err().unwrap();
            assert_eq!(
                format!("{deep_null}"),
                "field `outer`: field `middle`: field `inner`: invalid type: null, expected a record"
            );
        }

        struct NewlineErr(String);
        impl fmt::Debug for NewlineErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                writeln!(f, "{}", self.0)
            }
        }
        impl fmt::Display for NewlineErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                writeln!(f, "{}", self.0)
            }
        }
        impl core::error::Error for NewlineErr {}
        impl de::Error for NewlineErr {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(format!("{msg}"))
            }
        }

        struct DebugWrapErr(String);
        impl fmt::Debug for DebugWrapErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "Wrap({:?})", self.0)
            }
        }
        impl fmt::Display for DebugWrapErr {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                write!(f, "Wrap({:?})", self.0)
            }
        }
        impl core::error::Error for DebugWrapErr {}
        impl de::Error for DebugWrapErr {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(format!("{msg}"))
            }
        }

        #[test]
        fn recovers_raw_and_escape_default_custom_tags() {
            struct ByteByByte<'a>(&'a str);
            impl fmt::Display for ByteByByte<'_> {
                fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                    for i in 0..self.0.len() {
                        let _ = f.write_str(&self.0[i..=i]);
                    }
                    Ok(())
                }
            }

            let label = FieldLabel::Single("x");
            // CustomTagFinder handles multi-chunk trailing text, prefixes (e.g. TOML headers),
            // invalid/restarted tags, partial prefix/suffix restarts, single-byte chunk splits,
            // and `str::escape_default` tag forms without heap allocation.
            assert_eq!(
                find_custom_tag(&format_args!("{} trailing", CustomTag(TAG_PRIMARY))),
                Some(TAG_PRIMARY)
            );
            assert_eq!(
                find_custom_tag(&format_args!("prefix \0__verin_c0x \0__verin_c1\0{}", " after")),
                Some(TAG_SECONDARY)
            );
            assert_eq!(find_custom_tag(&"\0__ver\0__verin_c0\0"), Some(TAG_PRIMARY));
            assert_eq!(find_custom_tag(&"\0__verin_c\0__verin_c0\0"), Some(TAG_PRIMARY));
            assert_eq!(find_custom_tag(&"\0__verin_c9\0\0__verin_c0\0"), Some(TAG_PRIMARY));
            let esc_primary: String =
                format!("{}", CustomTag(TAG_PRIMARY)).escape_default().collect();
            let esc_secondary: String =
                format!("{}", CustomTag(TAG_SECONDARY)).escape_default().collect();
            assert_eq!(find_custom_tag(&format_args!("{esc_primary} trailing")), Some(TAG_PRIMARY));
            assert_eq!(
                find_custom_tag(&format_args!("\\u{{0}}__verin_c0\\uX{esc_secondary} trailing")),
                Some(TAG_SECONDARY)
            );
            assert_eq!(
                find_custom_tag(&r"\u{0}__verin_c0\u\u{0}__verin_c1\u{0}"),
                Some(TAG_SECONDARY)
            );
            assert_eq!(find_custom_tag(&ByteByByte("\0__verin_c0\0")), Some(TAG_PRIMARY));
            assert_eq!(find_custom_tag(&ByteByByte("\0__verin_c1\0")), Some(TAG_SECONDARY));
            assert_eq!(find_custom_tag(&ByteByByte(&esc_primary)), Some(TAG_PRIMARY));
            assert_eq!(find_custom_tag(&ByteByByte(&esc_secondary)), Some(TAG_SECONDARY));
            let dbg_primary = format!("{:?}", format!("{}", CustomTag(TAG_PRIMARY)));
            let dbg_secondary = format!("{:?}", format!("{}", CustomTag(TAG_SECONDARY)));
            assert_eq!(find_custom_tag(&format_args!("{dbg_primary} trailing")), Some(TAG_PRIMARY));
            assert_eq!(
                find_custom_tag(&format_args!("\\0__verin_c0\\X{dbg_secondary} trailing")),
                Some(TAG_SECONDARY)
            );
            assert_eq!(find_custom_tag(&ByteByByte(&dbg_primary)), Some(TAG_PRIMARY));
            assert_eq!(find_custom_tag(&ByteByByte(&dbg_secondary)), Some(TAG_SECONDARY));
            assert_eq!(find_custom_tag(&"plain error"), None);
            // Escaping `de::Error::custom` (`escape_default`) still recovers the stored custom
            // error text with its field label instead of leaking the escaped tag.
            let mut slot_errs = Vec::new();
            let esc_res = finish_erased::<u8, TestErr>(
                Err(TestErr(esc_primary)),
                &mut slot_errs,
                Some(ErasedError::custom("bad-escaped")),
                None,
            )
            .unwrap_err();
            assert_eq!(esc_res.into_error(&mut slot_errs, label).0, "field `x`: bad-escaped");
        }

        #[test]
        fn recovers_debug_escaped_custom_tag_through_nested_sequence() {
            struct DebugWrapSeqDe;
            impl<'de> Deserializer<'de> for DebugWrapSeqDe {
                type Error = DebugWrapErr;
                fn deserialize_any<V: Visitor<'de>>(
                    self,
                    visitor: V,
                ) -> Result<V::Value, DebugWrapErr> {
                    struct OneSeq;
                    impl<'de> SeqAccess<'de> for OneSeq {
                        type Error = DebugWrapErr;
                        fn next_element_seed<T: DeserializeSeed<'de>>(
                            &mut self,
                            seed: T,
                        ) -> Result<Option<T::Value>, DebugWrapErr> {
                            seed.deserialize(
                                serde::de::value::BoolDeserializer::<DebugWrapErr>::new(true),
                            )
                            .map(Some)
                        }
                    }
                    visitor.visit_seq(OneSeq)
                }
                serde::forward_to_deserialize_any! {
                    bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                    bytes byte_buf option unit unit_struct newtype_struct seq tuple
                    tuple_struct map struct enum identifier ignored_any
                }
            }

            let outer = FieldLabel::Single("x");
            assert_eq!(format!("{:?}", DebugWrapErr(String::from("dbg"))), "Wrap(\"dbg\")");
            let debug_nested_err =
                deserialize_with_label::<Vec<u8>, _>(DebugWrapSeqDe, outer).unwrap_err();
            assert_eq!(
                format!("{debug_nested_err}"),
                "Wrap(\"field `x`: invalid type: boolean `true`, expected u8\")"
            );
        }

        #[test]
        fn strips_format_decoration_without_double_escaping_in_store_and_erase() {
            let outer = FieldLabel::Single("x");
            assert_eq!(format!("{:?}", NewlineErr(String::from("dbg"))), "dbg\n");

            let mut nl_errs = Vec::new();
            let stored_nl = store_and_erase(
                NewlineErr(String::from("invalid type: boolean `true`, expected u8")),
                &mut nl_errs,
            );
            assert_eq!(
                format!("{}", stored_nl.into_error(&mut nl_errs, outer)),
                "field `x`: invalid type: boolean `true`, expected u8\n"
            );

            // `{:?}`-escaping formats (such as `ciborium`) fail closed on decoration
            // stripping so quoted structural errors are never double-escaped.
            let mut dbg_errs = Vec::new();
            let quoted = DebugWrapErr(String::from("invalid type: string \"a\\\"b\", expected x"));
            let stored_quoted = store_and_erase(quoted, &mut dbg_errs);
            assert_eq!(
                format!("{}", stored_quoted.into_error(&mut dbg_errs, outer)),
                "Wrap(\"invalid type: string \\\"a\\\\\\\"b\\\", expected x\")"
            );
        }

        struct CustomSeed(&'static str);

        impl<'de> DeserializeSeed<'de> for CustomSeed {
            type Value = u8;

            fn deserialize<D: Deserializer<'de>>(self, _d: D) -> Result<u8, D::Error> {
                Err(D::Error::custom(self.0))
            }
        }

        #[derive(Clone, Copy)]
        enum MapMode {
            KeepKeyAfterValue,
            EofBeforeValue,
            RecoverKeyThenNativeValue,
            RecoverKeyThenCustomValue,
            FailKeyOnly,
        }

        struct RecoverMap(MapMode);

        impl<'de> MapAccess<'de> for RecoverMap {
            type Error = TestErr;

            fn next_key_seed<K: DeserializeSeed<'de>>(
                &mut self,
                _seed: K,
            ) -> Result<Option<K::Value>, TestErr> {
                Ok(None)
            }

            fn next_value_seed<V: DeserializeSeed<'de>>(
                &mut self,
                _seed: V,
            ) -> Result<V::Value, TestErr> {
                Err(TestErr(String::from("unused")))
            }

            fn next_entry_seed<K: DeserializeSeed<'de>, V: DeserializeSeed<'de>>(
                &mut self,
                kseed: K,
                vseed: V,
            ) -> Result<Option<(K::Value, V::Value)>, TestErr> {
                let key_res = kseed.deserialize(ProbeDe::OK);
                match self.0 {
                    MapMode::KeepKeyAfterValue => {
                        drop(vseed.deserialize(ProbeDe::OK));
                        drop(key_res?);
                    }
                    MapMode::EofBeforeValue => {
                        drop(key_res);
                        return Err(TestErr(String::from("eof-before-value")));
                    }
                    MapMode::RecoverKeyThenNativeValue => {
                        drop(key_res);
                        let bad_val = ProbeDe { fail: ProbeFail::Seq, ..ProbeDe::OK };
                        drop(vseed.deserialize(bad_val)?);
                    }
                    MapMode::RecoverKeyThenCustomValue => {
                        drop(key_res);
                        drop(vseed.deserialize(ProbeDe::OK)?);
                    }
                    MapMode::FailKeyOnly => drop(key_res?),
                }
                Ok(None)
            }
        }

        fn run_recover_err<'de>(
            mode: MapMode,
            kseed: &mut dyn ErasedSeed<'de>,
            vseed: &mut dyn ErasedSeed<'de>,
        ) -> String {
            let mut slot = MapSlot { map: RecoverMap(mode), errs: Vec::new() };
            let err = slot.next_entry(kseed, vseed).unwrap_err();
            err.into_error(&mut slot.errs, FieldLabel::Single("x")).0
        }

        #[test]
        fn keeps_indexed_errors_and_recovers_map_entry_values() {
            let label = FieldLabel::Single("x");
            let mut errs = Vec::new();
            let first = store_and_erase(TestErr(String::from("first")), &mut errs);
            let _second = store_and_erase(TestErr(String::from("second")), &mut errs);
            assert_eq!(first.into_error(&mut errs, label).0, "first");

            let mut keep_slot =
                MapSlot { map: RecoverMap(MapMode::KeepKeyAfterValue), errs: Vec::new() };
            assert!(
                !keep_slot
                    .next_key(&mut SeedSlot { seed: Some(PhantomData::<u8>), out: None })
                    .unwrap()
            );
            assert!(
                keep_slot
                    .next_value(&mut SeedSlot { seed: Some(PhantomData::<u8>), out: None })
                    .is_err()
            );
            assert_eq!(
                run_recover_err(
                    MapMode::KeepKeyAfterValue,
                    &mut SeedSlot { seed: Some(CustomSeed("bad-key")), out: None },
                    &mut SeedSlot { seed: Some(CustomSeed("bad-val")), out: None },
                ),
                "field `x`: bad-key"
            );
            assert_eq!(
                run_recover_err(
                    MapMode::EofBeforeValue,
                    &mut SeedSlot { seed: Some(CustomSeed("bad-key")), out: None },
                    &mut SeedSlot { seed: Some(PhantomData::<u8>), out: None },
                ),
                "eof-before-value"
            );
            assert_eq!(
                run_recover_err(
                    MapMode::RecoverKeyThenNativeValue,
                    &mut SeedSlot { seed: Some(CustomSeed("bad-key")), out: None },
                    &mut SeedSlot { seed: Some(PhantomData::<Vec<u8>>), out: None },
                ),
                "seq-fail"
            );
            assert_eq!(
                run_recover_err(
                    MapMode::RecoverKeyThenCustomValue,
                    &mut SeedSlot { seed: Some(CustomSeed("bad-key")), out: None },
                    &mut SeedSlot { seed: Some(CustomSeed("bad-val")), out: None },
                ),
                "field `x`: bad-val"
            );
            assert_eq!(
                run_recover_err(
                    MapMode::FailKeyOnly,
                    &mut SeedSlot { seed: Some(CustomSeed("bad-key")), out: None },
                    &mut SeedSlot { seed: Some(PhantomData::<u8>), out: None },
                ),
                "field `x`: bad-key"
            );
            let mut ok_slot = MapSlot { map: RecoverMap(MapMode::FailKeyOnly), errs: Vec::new() };
            assert!(
                !ok_slot
                    .next_entry(
                        &mut SeedSlot { seed: Some(PhantomData::<u8>), out: None },
                        &mut SeedSlot { seed: Some(PhantomData::<u8>), out: None },
                    )
                    .unwrap()
            );
        }

        #[test]
        fn flattens_nested_labeled_calls() {
            type Port = Refined<u8, AtLeast<1>>;
            struct NestedProbe;
            impl<'de> Deserialize<'de> for NestedProbe {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    deserialize_with_label::<Port, _>(d, FieldLabel::Single("inner")).map(|_| Self)
                }
            }

            let label = FieldLabel::Single("x");
            let invalid_val = ErasedError::invalid_value(Unexpected::Unsigned(0), &"nonzero");
            assert_eq!(format!("{invalid_val}"), "invalid value: integer `0`, expected nonzero");
            assert_eq!(
                invalid_val.into_error(&mut [] as &mut [Option<TestErr>], label).0,
                "field `x`: invalid value: integer `0`, expected nonzero"
            );

            let invalid_len = ErasedError::invalid_length(0, &"2");
            assert_eq!(format!("{invalid_len}"), "invalid length 0, expected 2");
            assert_eq!(
                invalid_len.into_error(&mut [] as &mut [Option<TestErr>], label).0,
                "field `x`: invalid length 0, expected 2"
            );

            let unknown_variant = ErasedError::unknown_variant("Z", &["A"]);
            assert_eq!(format!("{unknown_variant}"), "unknown variant `Z`, expected `A`");
            assert_eq!(
                unknown_variant.into_error(&mut [] as &mut [Option<TestErr>], label).0,
                "field `x`: unknown variant `Z`, expected `A`"
            );

            // Re-entering deserialize_with_label on an already-labeled Deserializer stays flat
            // and composes outer and inner labels on both domain and structural carrier errors.
            assert!(deserialize_with_label::<NestedProbe, _>(serde_json::json!(2), label).is_ok());
            let nested_custom =
                deserialize_with_label::<NestedProbe, _>(serde_json::json!(0), label)
                    .err()
                    .unwrap();
            assert_eq!(
                format!("{nested_custom}"),
                "field `x`: field `inner`: value 0 is below the allowed minimum"
            );
            let nested_structural =
                deserialize_with_label::<NestedProbe, _>(serde_json::json!(300), label)
                    .err()
                    .unwrap();
            assert_eq!(
                format!("{nested_structural}"),
                "field `x`: field `inner`: invalid value: integer `300`, expected u8"
            );

            // Native syntax errors flowing back through a flattened nested call stay verbatim.
            let mut syntax_de = serde_json::Deserializer::from_str("!");
            let nested_syntax =
                deserialize_with_label::<NestedProbe, _>(&mut syntax_de, label).err().unwrap();
            assert!(nested_syntax.is_syntax());
            assert!(!format!("{nested_syntax}").contains("field `"));

            // `serde_json` formats `ExpectedNumericKey` with an `invalid value: ` prefix
            // while classifying it as `Category::Syntax`; preserve its syntax category.
            let mut key_syntax_de = serde_json::Deserializer::from_str(r#"{"abc":1}"#);
            let key_syntax =
                deserialize_with_label::<BTreeMap<u8, u8>, _>(&mut key_syntax_de, label)
                    .err()
                    .unwrap();
            assert!(key_syntax.is_syntax(), "expected syntax category, got {key_syntax}");
        }

        #[test]
        fn preserves_unlabeled_and_deeply_nested_labeled_paths() {
            type Port = Refined<u8, AtLeast<1>>;
            type Deep = BTreeMap<String, BTreeMap<Port, Option<Box<Vec<BTreeMap<Port, u8>>>>>>;

            let root_err =
                deserialize_with_label::<Port, _>(serde_json::json!(0), FieldLabel::None)
                    .unwrap_err();
            assert_eq!(format!("{root_err}"), "value 0 is below the allowed minimum");

            let deep_err = deserialize_with_label::<Deep, _>(
                serde_json::json!({"a": {"1": [{"0": 2}]}}),
                FieldLabel::Single("groups"),
            )
            .unwrap_err();
            assert_eq!(
                format!("{deep_err}"),
                "field `groups`: value 0 is below the allowed minimum"
            );

            let ok = deserialize_with_label::<Deep, _>(
                serde_json::json!({"a": {"1": [{"2": 3}]}}),
                FieldLabel::Single("groups"),
            )
            .unwrap();
            assert_eq!(ok["a"][&Port::try_new(1).unwrap()].as_deref().unwrap().len(), 1);
        }

        #[test]
        fn captures_scalar_and_newtype_keys_while_skipping_non_scalar_keys() {
            struct NewtypeKey(String);
            impl<'de> Deserialize<'de> for NewtypeKey {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    struct V;
                    impl<'de> Visitor<'de> for V {
                        type Value = NewtypeKey;
                        fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                            f.write_str("newtype")
                        }
                        fn visit_newtype_struct<D: Deserializer<'de>>(
                            self,
                            d: D,
                        ) -> Result<Self::Value, D::Error> {
                            String::deserialize(d).map(NewtypeKey)
                        }
                    }
                    d.deserialize_newtype_struct("NewtypeKey", V)
                }
            }

            let mut cap = None;
            let got = deserialize_seed_capturing_key(
                serde_json::json!("abc"),
                PhantomData::<NewtypeKey>,
                &mut cap,
            )
            .unwrap();
            assert_eq!(got.0, "abc");
            assert_eq!(cap.as_deref(), Some("abc"));

            let mut cap = None;
            let err = deserialize_seed_capturing_key(
                serde::de::IntoDeserializer::<TestErr>::into_deserializer(1u8),
                PhantomData::<NewtypeKey>,
                &mut cap,
            )
            .err()
            .unwrap();
            assert!(err.0.contains("newtype"), "{err}");

            let mut cap = None;
            let vec_val =
                deserialize_seed_capturing_key(ProbeDe::OK, PhantomData::<Vec<u8>>, &mut cap)
                    .unwrap();
            assert_eq!(vec_val, alloc::vec![1]);
            assert_eq!(cap, None);
        }

        #[test]
        fn captures_keys_inside_outer_labeled_deserializer() {
            struct CaptureInsideLabeled(Option<String>);
            impl<'de> Deserialize<'de> for CaptureInsideLabeled {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    let mut cap = None;
                    drop(deserialize_seed_capturing_key(
                        d,
                        PhantomData::<serde_json::Value>,
                        &mut cap,
                    )?);
                    Ok(Self(cap))
                }
            }
            struct CaptureLabeledU16;
            impl<'de> Deserialize<'de> for CaptureLabeledU16 {
                fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                    struct InnerSeed;
                    impl<'de> DeserializeSeed<'de> for InnerSeed {
                        type Value = u16;
                        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<u16, D::Error> {
                            deserialize_with_label(d, FieldLabel::Single("key"))
                        }
                    }
                    let mut cap = None;
                    let _ = deserialize_seed_capturing_key(d, InnerSeed, &mut cap)?;
                    Ok(Self)
                }
            }

            let outer = FieldLabel::Single("outer");
            let mut de_abc = serde_json::Deserializer::from_str("\"abc\"");
            let got_abc =
                deserialize_with_label::<CaptureInsideLabeled, _>(&mut de_abc, outer).unwrap();
            assert_eq!(got_abc.0.as_deref(), Some("abc"));

            let mut de_empty = serde_json::Deserializer::from_str("\"\"");
            let got_empty =
                deserialize_with_label::<CaptureInsideLabeled, _>(&mut de_empty, outer).unwrap();
            assert_eq!(got_empty.0.as_deref(), Some(""));

            let mut de_seq = serde_json::Deserializer::from_str("[1]");
            let got_seq =
                deserialize_with_label::<CaptureInsideLabeled, _>(&mut de_seq, outer).unwrap();
            assert_eq!(got_seq.0, None);

            let mut de_syntax = serde_json::Deserializer::from_str("!");
            let syntax_err =
                deserialize_with_label::<CaptureInsideLabeled, _>(&mut de_syntax, outer)
                    .err()
                    .unwrap();
            assert!(syntax_err.is_syntax());

            let mut de_ok = serde_json::Deserializer::from_str("7");
            assert!(deserialize_with_label::<CaptureLabeledU16, _>(&mut de_ok, outer).is_ok());

            let mut de_float =
                serde_json::Deserializer::from_str("44444444444444444444444444444444");
            let key_float_err =
                deserialize_with_label::<CaptureLabeledU16, _>(&mut de_float, outer).err().unwrap();
            assert_eq!(
                format!("{key_float_err}"),
                "field `outer`: field `key`: invalid type: floating point `4.444444444444445e+31`, expected u16"
            );

            // Empty `KeyCaptureMap` and unexpected-type `expecting` fallbacks.
            let mut empty_cap = None;
            let empty_map_err = NestedKeyCaptureVisitor {
                seed: PhantomData::<serde_json::Value>,
                captured: &mut empty_cap,
            }
            .visit_map(KeyCaptureMap { inner: None, captured: None })
            .unwrap_err();
            assert_eq!(format!("{empty_map_err}"), "key capture deserializer did not run");

            let expecting_key_err = serde::de::value::U8Deserializer::<TestErr>::new(1)
                .deserialize_newtype_struct(
                    "",
                    NestedKeyCaptureVisitor {
                        seed: PhantomData::<serde_json::Value>,
                        captured: &mut empty_cap,
                    },
                )
                .unwrap_err();
            assert!(expecting_key_err.0.contains("a map key"), "{expecting_key_err}");

            let expecting_captured_err = CapturedKeySeed
                .deserialize(serde::de::value::U8Deserializer::<TestErr>::new(1))
                .unwrap_err();
            assert!(
                expecting_captured_err.0.contains("a captured key"),
                "{expecting_captured_err}"
            );
        }

        #[test]
        fn rejects_and_bounds_captured_scalar_keys() {
            type ShortKey = Refined<String, crate::StrRule<crate::LenBytes<1, 4>>>;

            // Rejected keys must never commit a captured label.
            let oversized = "a".repeat(256);
            let mut cap = None;
            let err = deserialize_seed_capturing_key(
                serde::de::value::StrDeserializer::<TestErr>::new(&oversized),
                PhantomData::<ShortKey>,
                &mut cap,
            )
            .unwrap_err();
            assert_eq!(err.0, "string byte length exceeds ingress cap");
            assert_eq!(cap, None);

            let mut cap = None;
            let err = deserialize_seed_capturing_key(
                serde::de::value::BytesDeserializer::<TestErr>::new(oversized.as_bytes()),
                PhantomData::<ShortKey>,
                &mut cap,
            )
            .unwrap_err();
            assert_eq!(err.0, "string byte length exceeds ingress cap");
            assert_eq!(cap, None);

            let long_ascii = "a".repeat(80);
            let want_ascii = format!("{}...", "a".repeat(61));
            let long_utf8 = "é".repeat(40);
            let want_utf8 = format!("{}...", "é".repeat(30));
            let long_invalid = alloc::vec![0xffu8; 80];

            let scalar_cases: [(VisitVal<'_, '_>, Option<&str>); 26] = [
                (VisitVal::Bool(true), Some("true")),
                (VisitVal::I8(-1), Some("-1")),
                (VisitVal::I16(-2), Some("-2")),
                (VisitVal::I32(-3), Some("-3")),
                (VisitVal::I64(-4), Some("-4")),
                (VisitVal::I128(-5), Some("-5")),
                (VisitVal::U8(1), Some("1")),
                (VisitVal::U16(2), Some("2")),
                (VisitVal::U32(3), Some("3")),
                (VisitVal::U64(4), Some("4")),
                (VisitVal::U128(5), Some("5")),
                (VisitVal::Char('z'), Some("z")),
                (VisitVal::Str("s"), Some("s")),
                (VisitVal::BorrowedStr("bs"), Some("bs")),
                (VisitVal::Str(&long_ascii), Some(want_ascii.as_str())),
                (VisitVal::BorrowedStr(&long_utf8), Some(want_utf8.as_str())),
                (VisitVal::String(String::from("own")), Some("own")),
                (VisitVal::String(long_utf8.clone()), Some(want_utf8.as_str())),
                (VisitVal::Bytes(b"utf8"), Some("utf8")),
                (VisitVal::Bytes(long_ascii.as_bytes()), Some(want_ascii.as_str())),
                (VisitVal::BorrowedBytes(long_utf8.as_bytes()), Some(want_utf8.as_str())),
                (VisitVal::BorrowedBytes(b"\xff"), None),
                (VisitVal::Bytes(&long_invalid), None),
                (VisitVal::ByteBuf(alloc::vec![b'o', b'k']), Some("ok")),
                (VisitVal::ByteBuf(long_invalid.clone()), None),
                (VisitVal::Unit, None),
            ];
            for (val, expected) in scalar_cases {
                let got = snapshot_scalar_key(&val).into_label();
                assert_eq!(got.as_deref(), expected);
                if let Some(label) = got {
                    assert!(label.len() <= MAX_KEY_LABEL_BYTES);
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod deserialize_with_label {
        use alloc::boxed::Box;
        use alloc::collections::BTreeMap;
        use alloc::format;
        use alloc::string::String;
        use alloc::vec::Vec;

        use proptest::prelude::*;

        use super::super::deserialize_with_label;
        use crate::boundary::field_label::FieldLabel;
        use crate::boundary::serde::DeserializeLabeled as _;
        use crate::{AtLeast, Refined};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn deeply_nested_mixed_maps_match_labeled_component_errors(
                outer in any::<u8>(),
                inner in any::<u8>(),
                val in any::<u8>(),
                labeled in any::<bool>(),
            ) {
                type Port = Refined<u8, AtLeast<128>>;
                type Leaf = BTreeMap<Port, u8>;
                type Deep = BTreeMap<String, BTreeMap<Port, Option<Box<Vec<Leaf>>>>>;
                let parent = FieldLabel::Single("cfg");
                let label = if labeled { parent.child("groups") } else { FieldLabel::None };
                let msg = |e: serde_json::Error| format!("{e}");
                let port = |n| Port::deserialize_labeled(serde_json::json!(n), label);
                let json = serde_json::json!({
                    "k": { (format!("{outer}")): [{ (format!("{inner}")): val }] }
                });

                let actual = deserialize_with_label::<Deep, _>(json, label);

                let expected = port(outer).and_then(|ok_outer| {
                    let leaf = Leaf::from([(port(inner)?, val)]);
                    let mid = BTreeMap::from([(ok_outer, Some(Box::new(alloc::vec![leaf])))]);
                    Ok(Deep::from([(String::from("k"), mid)]))
                });
                prop_assert_eq!(actual.map_err(msg), expected.map_err(msg));
            }
        }
    }
}

//! Field-path labels prefixed onto Verin's Serde validation errors.

use core::fmt::{self, Display, Formatter, Write as _};

use serde::de::value::Error as Native;
use serde::de::{self, Error as _};

const DISPLAY_PROBE: &str = "__verin_display_probe__\"\\";

/// Returns `true` when `E::custom` renders its message verbatim without
/// escaping quotes/backslashes or wrapping it in outer syntax such as variant
/// names or trailing newlines.
#[inline]
pub(crate) fn is_display_transparent<E: de::Error>() -> bool {
    alloc::format!("{}", E::custom(DISPLAY_PROBE)) == DISPLAY_PROBE
}

pub(crate) fn render_labeled_err(
    transparent: bool,
    render_target: &dyn Fn() -> alloc::string::String,
    render_native: &dyn Fn() -> alloc::string::String,
) -> alloc::string::String {
    if transparent { render_target() } else { render_native() }
}

fn strip_probe_envelope<'a>(probe: &str, msg: &'a str) -> Option<&'a str> {
    let (before, after) = probe.split_once(DISPLAY_PROBE)?;
    msg.strip_prefix(before)?.strip_suffix(after)
}

/// Strip any constant unescaped prefix/suffix that `E::custom` adds around its
/// message (such as trailing newlines), returning `Some(body)` when `E::custom`
/// preserves quotes and backslashes verbatim and `msg` matches that envelope,
/// or `None` when `E::custom` escapes its message (such as `{:?}`-formatted
/// wrappers) or `msg` does not match.
#[inline]
pub(crate) fn strip_error_decoration<E: de::Error>(msg: &str) -> Option<&str> {
    let probe = alloc::format!("{}", E::custom(DISPLAY_PROBE));
    strip_probe_envelope(&probe, msg)
}

/// Stack-allocated field-path label threaded through Verin's generated Serde
/// readers so nominal domains, custom [`crate::DeserializeRule`]s, and nested
/// `#[verin::model]` fields report their enclosing field identity without heap
/// allocation or altering native Serde syntax/EOF error categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldLabel<'a> {
    /// Unlabeled root deserialization.
    None,
    /// Single top-level model field label.
    Single(&'static str),
    /// Nested field label under an enclosing model field path.
    Nested(&'a FieldLabel<'a>, &'static str),
    /// Sequence or tuple element index under an enclosing path.
    Index(&'a FieldLabel<'a>, usize),
    /// Map entry key under an enclosing path.
    Key(&'a FieldLabel<'a>, &'a str),
}

impl<'a> FieldLabel<'a> {
    /// Convert an optional single field label into a [`FieldLabel`].
    #[must_use]
    #[inline]
    pub const fn from_opt(label: Option<&'static str>) -> FieldLabel<'static> {
        match label {
            Some(field) => FieldLabel::Single(field),
            None => FieldLabel::None,
        }
    }

    /// Extend `self` with a child field name.
    #[must_use]
    #[inline]
    pub const fn child(&'a self, field: &'static str) -> Self {
        match self {
            Self::None => Self::Single(field),
            Self::Single(_) | Self::Nested(_, _) | Self::Index(_, _) | Self::Key(_, _) => {
                Self::Nested(self, field)
            }
        }
    }

    /// Extend `self` with a sequence or tuple element index.
    #[must_use]
    #[inline]
    pub const fn index(&'a self, idx: usize) -> Self {
        Self::Index(self, idx)
    }

    /// Extend `self` with a map entry key.
    #[must_use]
    #[inline]
    pub const fn key(&'a self, key: &'a str) -> Self {
        Self::Key(self, key)
    }

    /// Return the innermost field name, if any.
    #[must_use]
    #[inline]
    pub const fn leaf(&self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Single(field) | Self::Nested(_, field) => Some(field),
            Self::Index(parent, _) | Self::Key(parent, _) => parent.leaf(),
        }
    }

    /// Format a custom Serde error prefixed with `self` when present.
    #[inline]
    pub fn format_err<E: de::Error>(self, err: impl Display) -> E {
        match self {
            Self::None => E::custom(err),
            Self::Single(_) | Self::Nested(_, _) | Self::Index(_, _) | Self::Key(_, _) => {
                E::custom(format_args!("{self}{err}"))
            }
        }
    }

    #[inline]
    fn format_delegated_err<E: de::Error>(
        self,
        make_target: impl Fn() -> E,
        make_native: impl Fn() -> Native,
    ) -> E {
        match self {
            Self::None => make_target(),
            Self::Single(_) | Self::Nested(_, _) | Self::Index(_, _) | Self::Key(_, _) => {
                let text = render_labeled_err(
                    is_display_transparent::<E>(),
                    &|| alloc::format!("{}", make_target()),
                    &|| alloc::format!("{}", make_native()),
                );
                self.format_err(text)
            }
        }
    }

    /// Return Serde's `missing_field` error, prefixed with `self` when labeled.
    #[inline]
    #[must_use]
    pub fn missing_field<E: de::Error>(self, field: &'static str) -> E {
        self.format_delegated_err(|| E::missing_field(field), || Native::missing_field(field))
    }

    /// Return Serde's `duplicate_field` error, prefixed with `self` when labeled.
    #[inline]
    #[must_use]
    pub fn duplicate_field<E: de::Error>(self, field: &'static str) -> E {
        self.format_delegated_err(|| E::duplicate_field(field), || Native::duplicate_field(field))
    }

    /// Return Serde's `unknown_field` error, prefixed with `self` when labeled.
    #[inline]
    #[must_use]
    pub fn unknown_field<E: de::Error>(self, field: &str, expected: &'static [&'static str]) -> E {
        self.format_delegated_err(
            || E::unknown_field(field, expected),
            || Native::unknown_field(field, expected),
        )
    }
}

struct EscapedKey<'a>(&'a str);

impl Display for EscapedKey<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.chars().try_for_each(|ch| match ch {
            '\\' => f.write_str("\\\\"),
            '`' => f.write_str("\\`"),
            c if c.is_control() => Display::fmt(&c.escape_debug(), f),
            c => f.write_char(c),
        })
    }
}

impl Display for FieldLabel<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => Ok(()),
            Self::Single(field) => write!(f, "field `{field}`: "),
            Self::Nested(parent, field) => write!(f, "{parent}field `{field}`: "),
            Self::Index(parent, idx) => write!(f, "{parent}index {idx}: "),
            Self::Key(parent, key) => write!(f, "{parent}key `{}`: ", EscapedKey(key)),
        }
    }
}

#[cfg(test)]
mod tests {
    mod field_label {
        mod from_opt {
            use super::super::super::FieldLabel;

            #[test]
            fn converts_option_into_field_label() {
                assert_eq!(FieldLabel::from_opt(None), FieldLabel::None);
                assert_eq!(FieldLabel::from_opt(Some("a")), FieldLabel::Single("a"));
            }
        }

        mod child {
            use super::super::super::FieldLabel;

            #[test]
            fn extends_none_single_nested_and_indexed_labels() {
                let root = FieldLabel::None;
                let first = root.child("outer");
                assert_eq!(first, FieldLabel::Single("outer"));
                let second = first.child("inner");
                assert_eq!(second, FieldLabel::Nested(&first, "inner"));
                let indexed = second.index(2);
                assert_eq!(indexed, FieldLabel::Index(&second, 2));
                let keyed = indexed.key("k");
                assert_eq!(keyed, FieldLabel::Key(&indexed, "k"));
                let third = keyed.child("leaf");
                assert_eq!(third, FieldLabel::Nested(&keyed, "leaf"));
            }
        }

        mod leaf {
            use super::super::super::FieldLabel;

            #[test]
            fn returns_innermost_field_name() {
                let root = FieldLabel::None;
                let first = root.child("outer");
                let second = first.child("inner");
                let indexed = second.index(3);
                let keyed = indexed.key("a");
                assert_eq!(root.leaf(), None);
                assert_eq!(root.index(0).leaf(), None);
                assert_eq!(root.key("a").leaf(), None);
                assert_eq!(first.leaf(), Some("outer"));
                assert_eq!(second.leaf(), Some("inner"));
                assert_eq!(indexed.leaf(), Some("inner"));
                assert_eq!(keyed.leaf(), Some("inner"));
            }
        }

        mod format_err {
            use super::super::super::FieldLabel;
            use crate::boundary::serde::test_support::TestErr;

            #[test]
            fn prefixes_custom_error_only_when_labeled() {
                let plain: TestErr = FieldLabel::None.format_err("boom");
                assert_eq!(plain.0, "boom");
                let single: TestErr = FieldLabel::Single("a").format_err("boom");
                assert_eq!(single.0, "field `a`: boom");
                let parent = FieldLabel::Single("a");
                let nested: TestErr = parent.child("b").format_err("boom");
                assert_eq!(nested.0, "field `a`: field `b`: boom");
                let indexed: TestErr = parent.index(1).format_err("boom");
                assert_eq!(indexed.0, "field `a`: index 1: boom");
                let keyed: TestErr = parent.key("k").format_err("boom");
                assert_eq!(keyed.0, "field `a`: key `k`: boom");
            }
        }

        mod field_errors {
            use super::super::super::FieldLabel;
            use crate::boundary::serde::test_support::TestErr;

            #[test]
            fn prefix_the_text_of_serde_only_when_labeled() {
                let outer = FieldLabel::Single("a");

                for (label, prefix) in [
                    (FieldLabel::None, ""),
                    (outer, "field `a`: "),
                    (outer.child("b"), "field `a`: field `b`: "),
                    (outer.index(2), "field `a`: index 2: "),
                    (outer.key("k"), "field `a`: key `k`: "),
                ] {
                    let missing: TestErr = label.missing_field("x");
                    let duplicate: TestErr = label.duplicate_field("x");
                    let unknown: TestErr = label.unknown_field("y", &["x"]);

                    assert_eq!(missing.0, alloc::format!("{prefix}missing field `x`"));
                    assert_eq!(duplicate.0, alloc::format!("{prefix}duplicate field `x`"));
                    assert_eq!(
                        unknown.0,
                        alloc::format!("{prefix}unknown field `y`, expected `x`")
                    );
                }
            }

            #[test]
            fn delegates_labeled_field_errors_when_format_is_display_transparent() {
                use alloc::format;
                use alloc::string::String;
                use core::fmt::{self, Formatter};

                use serde::de;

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
                    fn missing_field(field: &'static str) -> Self {
                        Self(format!("fmt-missing({field})"))
                    }
                    fn duplicate_field(field: &'static str) -> Self {
                        Self(format!("fmt-dup({field})"))
                    }
                    fn unknown_field(field: &str, expected: &'static [&'static str]) -> Self {
                        Self(format!("fmt-unknown({field}, {expected:?})"))
                    }
                }

                assert_eq!(format!("{:?}", FormatErr(String::from("dbg"))), "dbg");
                let root_missing: FormatErr = FieldLabel::None.missing_field("x");
                assert_eq!(root_missing.0, "fmt-missing(x)");

                let label = FieldLabel::Single("a");
                let missing: FormatErr = label.missing_field("x");
                let duplicate: FormatErr = label.duplicate_field("x");
                let unknown: FormatErr = label.unknown_field("y", &["x"]);
                assert_eq!(missing.0, "field `a`: fmt-missing(x)");
                assert_eq!(duplicate.0, "field `a`: fmt-dup(x)");
                assert_eq!(unknown.0, "field `a`: fmt-unknown(y, [\"x\"])");
            }

            #[test]
            fn avoids_double_wrapping_decorated_format_errors() {
                use alloc::format;
                use alloc::string::String;
                use core::fmt::{self, Formatter};

                use serde::de;

                struct WrapErr(String);
                impl fmt::Debug for WrapErr {
                    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                        write!(f, "Wrap({:?})", self.0)
                    }
                }
                impl fmt::Display for WrapErr {
                    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                        write!(f, "Wrap({:?})", self.0)
                    }
                }
                impl core::error::Error for WrapErr {}
                impl de::Error for WrapErr {
                    fn custom<T: fmt::Display>(msg: T) -> Self {
                        Self(format!("{msg}"))
                    }
                    fn missing_field(field: &'static str) -> Self {
                        Self(format!("raw-missing({field})"))
                    }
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

                assert_eq!(format!("{:?}", WrapErr(String::from("dbg"))), "Wrap(\"dbg\")");
                assert_eq!(format!("{:?}", NewlineErr(String::from("dbg"))), "dbg\n");

                let unlabeled_wrap: WrapErr = FieldLabel::None.missing_field("x");
                assert_eq!(format!("{unlabeled_wrap}"), "Wrap(\"raw-missing(x)\")");

                let label = FieldLabel::Single("a");
                let plain_wrap: WrapErr = label.format_err("boom");
                assert_eq!(format!("{plain_wrap}"), "Wrap(\"field `a`: boom\")");

                let wrap_missing: WrapErr = label.missing_field("x");
                let wrap_dup: WrapErr = label.duplicate_field("x");
                let wrap_unknown: WrapErr = label.unknown_field("y", &["x"]);
                assert_eq!(format!("{wrap_missing}"), "Wrap(\"field `a`: missing field `x`\")");
                assert_eq!(format!("{wrap_dup}"), "Wrap(\"field `a`: duplicate field `x`\")");
                assert_eq!(
                    format!("{wrap_unknown}"),
                    "Wrap(\"field `a`: unknown field `y`, expected `x`\")"
                );

                let nl_missing: NewlineErr = label.missing_field("x");
                let nl_dup: NewlineErr = label.duplicate_field("x");
                let nl_unknown: NewlineErr = label.unknown_field("y", &["x"]);
                assert_eq!(format!("{nl_missing}"), "field `a`: missing field `x`\n");
                assert_eq!(format!("{nl_dup}"), "field `a`: duplicate field `x`\n");
                assert_eq!(format!("{nl_unknown}"), "field `a`: unknown field `y`, expected `x`\n");
            }

            #[test]
            fn strips_only_unescaped_constant_envelopes() {
                use alloc::format;
                use alloc::string::String;
                use core::fmt::{self, Formatter};

                use serde::de;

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

                struct PlainWrapErr(String);
                impl fmt::Debug for PlainWrapErr {
                    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                        write!(f, "PlainWrap({})", self.0)
                    }
                }
                impl fmt::Display for PlainWrapErr {
                    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                        write!(f, "PlainWrap({})", self.0)
                    }
                }
                impl core::error::Error for PlainWrapErr {}
                impl de::Error for PlainWrapErr {
                    fn custom<T: fmt::Display>(msg: T) -> Self {
                        Self(format!("{msg}"))
                    }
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

                assert_eq!(format!("{:?}", DebugWrapErr(String::from("dbg"))), "Wrap(\"dbg\")");
                assert_eq!(format!("{:?}", PlainWrapErr(String::from("dbg"))), "PlainWrap(dbg)");
                assert_eq!(format!("{:?}", NewlineErr(String::from("dbg"))), "dbg\n");

                assert_eq!(super::super::super::strip_probe_envelope("opaque", "msg"), None);
                assert_eq!(
                    super::super::super::strip_error_decoration::<DebugWrapErr>(
                        "Wrap(\"invalid type: string \\\"a\\\", expected x\")"
                    ),
                    None
                );
                assert_eq!(
                    super::super::super::strip_error_decoration::<PlainWrapErr>("Syntax(5)"),
                    None
                );
                assert_eq!(
                    super::super::super::strip_error_decoration::<PlainWrapErr>(
                        "PlainWrap(unclosed"
                    ),
                    None
                );
                assert_eq!(
                    super::super::super::strip_error_decoration::<PlainWrapErr>(
                        "PlainWrap(invalid type: x)"
                    ),
                    Some("invalid type: x")
                );
                assert_eq!(
                    super::super::super::strip_error_decoration::<NewlineErr>("invalid type: x\n"),
                    Some("invalid type: x")
                );
            }
        }

        pub mod display {
            pub mod fmt {
                use alloc::format;

                use super::super::super::super::FieldLabel;

                #[test]
                fn formats_none_single_nested_and_indexed_paths() {
                    let root = FieldLabel::None;
                    let first = root.child("outer");
                    let second = first.child("inner");
                    let indexed = second.index(4);
                    let keyed = indexed.key("k");
                    assert_eq!(format!("{root}"), "");
                    assert_eq!(format!("{first}"), "field `outer`: ");
                    assert_eq!(format!("{second}"), "field `outer`: field `inner`: ");
                    assert_eq!(format!("{indexed}"), "field `outer`: field `inner`: index 4: ");
                    assert_eq!(
                        format!("{keyed}"),
                        "field `outer`: field `inner`: index 4: key `k`: "
                    );
                    assert_eq!(format!("{}", root.index(0)), "index 0: ");
                    assert_eq!(format!("{}", root.key("k")), "key `k`: ");
                    assert_eq!(format!("{}", root.key("first-class")), "key `first-class`: ");
                    assert_eq!(
                        format!("{}", first.key("a`b\nc\rd\t")),
                        "field `outer`: key `a\\`b\\nc\\rd\\t`: "
                    );
                    assert_eq!(format!("{}", root.key(r"a\")), r"key `a\\`: ");
                    assert_eq!(format!("{}", root.key(r"a\`b")), r"key `a\\\`b`: ");
                    assert_eq!(format!("{}", root.key(r"a\nb")), r"key `a\\nb`: ");
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    mod field_label {
        mod from_opt {
            use proptest::prelude::*;

            use super::super::super::FieldLabel;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn round_trips_leaf_from_opt(idx in 0usize..=3usize) {
                    let opt = [None, Some("a"), Some("b"), Some("c")][idx];
                    prop_assert_eq!(FieldLabel::from_opt(opt).leaf(), opt);
                }
            }
        }

        mod child {
            use alloc::format;

            use proptest::prelude::*;

            use super::super::super::FieldLabel;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn chains_arbitrary_depth_labels(a in 0usize..3usize, b in 0usize..3usize) {
                    let names = ["left", "right", "leaf"];
                    let root = FieldLabel::None;
                    let first = root.child(names[a]);
                    let second = first.child(names[b]);
                    let third = second.child("end");
                    prop_assert_eq!(first.leaf(), Some(names[a]));
                    prop_assert_eq!(second.leaf(), Some(names[b]));
                    let expected = format!(
                        "field `{}`: field `{}`: field `end`: ",
                        names[a], names[b]
                    );
                    prop_assert_eq!(format!("{third}"), expected);
                }
            }
        }

        mod leaf {
            use proptest::prelude::*;

            use super::super::super::FieldLabel;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn extracts_innermost_label(depth in 0usize..=2usize) {
                    let root = FieldLabel::None;
                    let one = root.child("a");
                    let two = one.child("b");
                    let got = match depth {
                        0 => root.leaf(),
                        1 => one.leaf(),
                        _ => two.leaf(),
                    };
                    let want = [None, Some("a"), Some("b")][depth];
                    prop_assert_eq!(got, want);
                }
            }
        }

        mod format_err {
            use alloc::format;

            use proptest::prelude::*;
            use proptest::string::string_regex;

            use super::super::super::FieldLabel;
            use crate::boundary::serde::test_support::TestErr;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn formats_error_with_prefix_iff_labeled(
                    msg in string_regex("[a-z]{1,8}").expect("valid pattern"),
                    depth in 0usize..=2usize,
                ) {
                    let root = FieldLabel::None;
                    let one = root.child("x");
                    let two = one.child("y");
                    let err: TestErr = match depth {
                        0 => root.format_err(&msg),
                        1 => one.format_err(&msg),
                        _ => two.format_err(&msg),
                    };
                    let expected = match depth {
                        0 => msg,
                        1 => format!("field `x`: {msg}"),
                        _ => format!("field `x`: field `y`: {msg}"),
                    };
                    prop_assert_eq!(err.0, expected);
                }
            }
        }

        pub mod display {
            pub mod fmt {
                use alloc::format;

                use proptest::prelude::*;

                use super::super::super::super::FieldLabel;

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn displays_exact_path(depth in 0usize..=2usize) {
                        let root = FieldLabel::None;
                        let one = root.child("p");
                        let two = one.child("q");
                        let rendered = match depth {
                            0 => format!("{root}"),
                            1 => format!("{one}"),
                            _ => format!("{two}"),
                        };
                        let expected = ["", "field `p`: ", "field `p`: field `q`: "][depth];
                        prop_assert_eq!(rendered, expected);
                    }
                }
            }
        }
    }
}

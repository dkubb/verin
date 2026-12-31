//! Normalized relative path predicate (`NormalRelativePath`) without roots or
//! `..` segments.

use core::error::Error;
use core::fmt::{self, Display, Formatter};
#[cfg(all(feature = "verus", verus_keep_ghost))]
use vstd::prelude::*;

use crate::kernel::Predicate;
use crate::kernel::sealed::Sealed;

/// Structured rejection error for [`NormalRelativePath`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathError {
    /// Path string was empty.
    Empty,
    /// Path contained a backslash, NUL, or ASCII control byte.
    ForbiddenByte {
        /// Byte offset of the first offending byte.
        byte_offset: usize,
        /// Offending byte value.
        byte: u8,
    },
    /// Path started with an absolute Unix root (`/`) or Windows drive prefix (`C:...`).
    AbsoluteRoot,
    /// Path contained an empty segment (`a//b` or trailing `/`).
    EmptySegment,
    /// Path contained a `.` current-directory segment.
    CurrentSegment,
    /// Path contained a `..` parent-directory segment.
    ParentSegment,
}

impl Display for PathError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("path must not be empty"),
            Self::ForbiddenByte { byte_offset, byte } => {
                write!(f, "forbidden path byte 0x{byte:02x} at offset {byte_offset}")
            }
            Self::AbsoluteRoot => {
                f.write_str("path must not start with `/` or a Windows drive prefix")
            }
            Self::EmptySegment => f.write_str("path must not contain empty segments"),
            Self::CurrentSegment => f.write_str("normalized path must not contain `.` segments"),
            Self::ParentSegment => f.write_str("path must not contain `..` parent segments"),
        }
    }
}

impl Error for PathError {}

/// Pure string predicate enforcing a normalized relative POSIX-style path.
///
/// Rejects empty strings, backslashes, NUL/control bytes, leading `/` or
/// Windows drive prefixes (`C:...`), empty segments (`a//b`, trailing `/`),
/// `.` segments, and `..` parent-directory segments.
///
/// This check inspects only the path text and never touches the filesystem; a
/// joined path can still escape its base directory through a symbolic link.
pub struct NormalRelativePath;

impl Sealed for NormalRelativePath {}

#[cfg(all(feature = "verus", verus_keep_ghost))]
vstd::prelude::verus! {
    /// Byte is allowed in a `NormalRelativePath` (not `\`, not control `< 0x20`, not DEL `0x7F`).
    pub open spec fn spec_path_byte_ok(b: u8) -> bool {
        b != b'\\' && b >= 0x20 && b != 0x7F
    }

    /// Byte is an ASCII letter (`A..=Z` or `a..=z`).
    pub open spec fn spec_ascii_alpha(b: u8) -> bool {
        (b'A' <= b && b <= b'Z') || (b'a' <= b && b <= b'z')
    }

    /// `(start, end)` delimits a maximal `/`-separated segment inside `bytes`.
    pub open spec fn spec_segment_bounds(bytes: vstd::prelude::Seq<u8>, start: int, end: int) -> bool {
        0 <= start && start <= end && end <= bytes.len()
            && (start == 0 || bytes[start - 1] == b'/')
            && (end == bytes.len() || bytes[end] == b'/')
            && (forall|k: int| start <= k && k < end ==> #[trigger] bytes[k] != b'/')
    }

    /// Segment `[start, end)` is non-empty and is neither `.` nor `..`.
    pub open spec fn spec_segment_ok(bytes: vstd::prelude::Seq<u8>, start: int, end: int) -> bool {
        let seg_len = end - start;
        seg_len > 0
            && !(seg_len == 1 && bytes[start] == b'.')
            && !(seg_len == 2 && bytes[start] == b'.' && bytes[start + 1] == b'.')
    }

    /// Complete mathematical specification of [`NormalRelativePath`].
    pub open spec fn spec_normal_relative_path(bytes: vstd::prelude::Seq<u8>) -> bool {
        bytes.len() > 0
            && (forall|i: int| 0 <= i && i < bytes.len() ==> spec_path_byte_ok(#[trigger] bytes[i]))
            && bytes[0] != b'/'
            && !(bytes.len() >= 2 && spec_ascii_alpha(bytes[0]) && bytes[1] == b':')
            && (forall|start: int, end: int|
                #[trigger] spec_segment_bounds(bytes, start, end)
                    ==> spec_segment_ok(bytes, start, end))
    }

    /// Mathematical characterization of the exact [`PathError`] reported for an
    /// invalid relative path segment.
    pub open spec fn spec_segment_err(
        bytes: vstd::prelude::Seq<u8>,
        start: int,
        end: int,
        err: PathError,
    ) -> bool {
        let seg_len = end - start;
        match err {
            PathError::EmptySegment => seg_len == 0,
            PathError::CurrentSegment => seg_len == 1 && bytes[start] == b'.',
            PathError::ParentSegment => seg_len == 2 && bytes[start] == b'.' && bytes[start + 1] == b'.',
            _ => false,
        }
    }

    /// Mathematical characterization of the exact [`PathError`] reported for an
    /// invalid relative path byte sequence, encoding the total deterministic
    /// precedence (`Empty` < first `ForbiddenByte` < `AbsoluteRoot` < earliest
    /// invalid segment).
    pub open spec fn spec_path_err(bytes: vstd::prelude::Seq<u8>, err: PathError) -> bool {
        match err {
            PathError::Empty => bytes.len() == 0,
            PathError::ForbiddenByte { byte_offset, byte } => {
                0 <= (byte_offset as int)
                    && (byte_offset as int) < bytes.len()
                    && bytes[byte_offset as int] == byte
                    && !spec_path_byte_ok(byte)
                    && (forall|j: int| 0 <= j && j < (byte_offset as int)
                        ==> spec_path_byte_ok(#[trigger] bytes[j]))
            }
            PathError::AbsoluteRoot => {
                bytes.len() > 0
                    && (forall|k: int| 0 <= k && k < bytes.len()
                        ==> spec_path_byte_ok(#[trigger] bytes[k]))
                    && (bytes[0] == b'/'
                        || (bytes.len() >= 2 && spec_ascii_alpha(bytes[0]) && bytes[1] == b':'))
            }
            PathError::EmptySegment | PathError::CurrentSegment | PathError::ParentSegment => {
                bytes.len() > 0
                    && (forall|k: int| 0 <= k && k < bytes.len()
                        ==> spec_path_byte_ok(#[trigger] bytes[k]))
                    && bytes[0] != b'/'
                    && !(bytes.len() >= 2 && spec_ascii_alpha(bytes[0]) && bytes[1] == b':')
                    && (exists|s: int, e: int|
                        #[trigger] spec_segment_bounds(bytes, s, e)
                        && spec_segment_err(bytes, s, e, err)
                        && (forall|s0: int, e0: int|
                            #[trigger] spec_segment_bounds(bytes, s0, e0) && e0 < s
                                ==> spec_segment_ok(bytes, s0, e0)))
            }
        }
    }

    /// Empty input satisfies exclusively [`PathError::Empty`] under [`spec_path_err`].
    pub proof fn lemma_empty_path_err_unique(err: PathError)
        ensures
            spec_path_err(vstd::prelude::Seq::<u8>::empty(), err) <==> (err == PathError::Empty),
    {
    }

    /// Every byte sequence satisfies at most one [`PathError`] under [`spec_path_err`].
    pub proof fn lemma_path_err_unique(
        bytes: vstd::prelude::Seq<u8>,
        e1: PathError,
        e2: PathError,
    )
        requires
            spec_path_err(bytes, e1),
            spec_path_err(bytes, e2),
        ensures
            e1 == e2,
    {
        match (e1, e2) {
            (
                PathError::ForbiddenByte { byte_offset: o1, byte: b1 },
                PathError::ForbiddenByte { byte_offset: o2, byte: b2 },
            ) => {
                if o1 < o2 {
                    assert(spec_path_byte_ok(bytes[o1 as int]));
                }
                if o2 < o1 {
                    assert(spec_path_byte_ok(bytes[o2 as int]));
                }
                assert(o1 == o2);
                assert(b1 == b2);
            }
            (
                PathError::EmptySegment | PathError::CurrentSegment | PathError::ParentSegment,
                PathError::EmptySegment | PathError::CurrentSegment | PathError::ParentSegment,
            ) => {
                let (s1, end1) = choose|s: int, e: int|
                    #[trigger] spec_segment_bounds(bytes, s, e)
                    && spec_segment_err(bytes, s, e, e1)
                    && (forall|s0: int, e0: int|
                        #[trigger] spec_segment_bounds(bytes, s0, e0) && e0 < s
                            ==> spec_segment_ok(bytes, s0, e0));
                let (s2, end2) = choose|s: int, e: int|
                    #[trigger] spec_segment_bounds(bytes, s, e)
                    && spec_segment_err(bytes, s, e, e2)
                    && (forall|s0: int, e0: int|
                        #[trigger] spec_segment_bounds(bytes, s0, e0) && e0 < s
                            ==> spec_segment_ok(bytes, s0, e0));
                assert(!spec_segment_ok(bytes, s1, end1));
                assert(!spec_segment_ok(bytes, s2, end2));
                if s1 < s2 {
                    if end1 >= s2 {
                        assert(bytes[s2 - 1] == b'/');
                        assert(s1 <= s2 - 1 && s2 - 1 < end1);
                        assert(bytes[s2 - 1] != b'/');
                    }
                    assert(end1 < s2);
                    assert(spec_segment_ok(bytes, s1, end1));
                }
                if s2 < s1 {
                    if end2 >= s1 {
                        assert(bytes[s1 - 1] == b'/');
                        assert(s2 <= s1 - 1 && s1 - 1 < end2);
                        assert(bytes[s1 - 1] != b'/');
                    }
                    assert(end2 < s1);
                    assert(spec_segment_ok(bytes, s2, end2));
                }
                assert(s1 == s2);
                if end1 < end2 {
                    assert(bytes[end1] == b'/');
                    assert(s2 <= end1 && end1 < end2);
                    assert(bytes[end1] != b'/');
                }
                if end2 < end1 {
                    assert(bytes[end2] == b'/');
                    assert(s1 <= end2 && end2 < end1);
                    assert(bytes[end2] != b'/');
                }
                assert(end1 == end2);
            }
            _ => {}
        }
    }

    /// Concrete precedence witnesses proving `/` maps uniquely to `AbsoluteRoot`,
    /// `./..` maps uniquely to `CurrentSegment`, and `/\` maps uniquely to
    /// `ForbiddenByte { byte_offset: 1, byte: b'\\' }`.
    pub proof fn lemma_path_err_precedence_witnesses() {
        let slash: Seq<u8> = seq![b'/'];
        assert(spec_path_err(slash, PathError::AbsoluteRoot));
        assert(!spec_path_err(slash, PathError::EmptySegment));

        let dot_dotdot: Seq<u8> = seq![b'.', b'/', b'.', b'.'];
        assert(spec_segment_bounds(dot_dotdot, 0, 1));
        assert(spec_segment_err(dot_dotdot, 0, 1, PathError::CurrentSegment));
        assert(spec_path_err(dot_dotdot, PathError::CurrentSegment));
        assert(!spec_path_err(dot_dotdot, PathError::ParentSegment)) by {
            if spec_path_err(dot_dotdot, PathError::ParentSegment) {
                lemma_path_err_unique(
                    dot_dotdot,
                    PathError::CurrentSegment,
                    PathError::ParentSegment,
                );
            }
        }

        let slash_backslash: Seq<u8> = seq![b'/', b'\\'];
        assert(spec_path_err(
            slash_backslash,
            PathError::ForbiddenByte { byte_offset: 1, byte: b'\\' },
        ));
        assert(!spec_path_err(slash_backslash, PathError::AbsoluteRoot));
    }

    fn check_path_segment(bytes: &[u8], start: usize, end: usize) -> (out: Result<(), PathError>)
        requires
            start <= end,
            end <= bytes@.len(),
        ensures
            out.is_ok() <==> spec_segment_ok(bytes@, start as int, end as int),
            out matches Err(err) ==> spec_segment_err(bytes@, start as int, end as int, err),
    {
        let seg_len = end - start;
        if seg_len == 0 {
            return Err(PathError::EmptySegment);
        }
        if seg_len == 1 && bytes[start] == b'.' {
            return Err(PathError::CurrentSegment);
        }
        if seg_len == 2 && bytes[start] == b'.' && bytes[start + 1] == b'.' {
            return Err(PathError::ParentSegment);
        }
        Ok(())
    }

    /// Verus-verified byte-slice validator for [`NormalRelativePath`].
    pub(crate) fn check_normal_relative_path_bytes(bytes: &[u8]) -> (out: Result<(), PathError>)
        ensures
            out.is_ok() <==> spec_normal_relative_path(bytes@),
            out matches Err(err) ==> spec_path_err(bytes@, err),
    {
        let len = bytes.len();
        if len == 0 {
            return Err(PathError::Empty);
        }

        let mut i: usize = 0;
        while i < len
            invariant
                0 <= i <= len,
                len == bytes@.len(),
                forall|j: int| 0 <= j && j < i ==> spec_path_byte_ok(#[trigger] bytes@[j]),
            decreases len - i,
        {
            let byte = bytes[i];
            if byte == b'\\' || byte < 0x20 || byte == 0x7F {
                proof {
                    assert(!spec_path_byte_ok(bytes@[i as int]));
                }
                return Err(PathError::ForbiddenByte { byte_offset: i, byte });
            }
            i += 1;
        }

        let b0 = bytes[0];
        let b0_alpha = (b'A' <= b0 && b0 <= b'Z') || (b'a' <= b0 && b0 <= b'z');
        if b0 == b'/' || (len >= 2 && b0_alpha && bytes[1] == b':') {
            return Err(PathError::AbsoluteRoot);
        }

        let mut seg_start: usize = 0;
        let mut pos: usize = seg_start;
        while pos < len
            invariant
                len == bytes@.len(),
                len > 0,
                forall|k: int| 0 <= k && k < len ==> spec_path_byte_ok(#[trigger] bytes@[k]),
                bytes@[0] != b'/',
                !(len >= 2 && spec_ascii_alpha(bytes@[0]) && bytes@[1] == b':'),
                0 <= seg_start <= pos <= len,
                seg_start == 0 || bytes@[seg_start as int - 1] == b'/',
                forall|k: int| seg_start <= k && k < pos ==> #[trigger] bytes@[k] != b'/',
                forall|s: int, e: int|
                    #[trigger] spec_segment_bounds(bytes@, s, e) && e < pos
                        ==> spec_segment_ok(bytes@, s, e),
            decreases len - pos,
        {
            if bytes[pos] == b'/' {
                proof {
                    assert(spec_segment_bounds(bytes@, seg_start as int, pos as int));
                }
                match check_path_segment(bytes, seg_start, pos) {
                    Ok(()) => {}
                    Err(err) => {
                        proof {
                            assert(spec_segment_bounds(bytes@, seg_start as int, pos as int));
                            assert(!spec_segment_ok(bytes@, seg_start as int, pos as int));
                        }
                        return Err(err);
                    }
                }
                let prev_seg_start = seg_start;
                seg_start = pos + 1;
                proof {
                    assert forall|s: int, e: int|
                        #[trigger] spec_segment_bounds(bytes@, s, e) && e < pos + 1
                            implies spec_segment_ok(bytes@, s, e)
                    by {
                        if e == pos {
                            if s < prev_seg_start as int {
                                assert(bytes@[prev_seg_start as int - 1] == b'/');
                            }
                            if s > prev_seg_start as int {
                                assert(bytes@[s - 1] == b'/');
                                assert(prev_seg_start as int <= s - 1 && s - 1 < pos as int);
                            }
                            assert(s == prev_seg_start as int);
                        }
                    };
                }
            }
            pos += 1;
        }

        proof {
            assert(spec_segment_bounds(bytes@, seg_start as int, len as int));
        }
        match check_path_segment(bytes, seg_start, len) {
            Ok(()) => {
                proof {
                    assert forall|s: int, e: int|
                        #[trigger] spec_segment_bounds(bytes@, s, e)
                            implies spec_segment_ok(bytes@, s, e)
                    by {
                        if e == len {
                            if s < seg_start as int {
                                assert(bytes@[seg_start as int - 1] == b'/');
                            }
                            if s > seg_start as int {
                                assert(bytes@[s - 1] == b'/');
                                assert(seg_start as int <= s - 1 && s - 1 < len as int);
                            }
                            assert(s == seg_start as int);
                        }
                    };
                }
                Ok(())
            }
            Err(err) => {
                proof {
                    assert(spec_segment_bounds(bytes@, seg_start as int, len as int));
                    assert(!spec_segment_ok(bytes@, seg_start as int, len as int));
                }
                Err(err)
            }
        }
    }
}

impl Predicate<str> for NormalRelativePath {
    const __VERIN_STR_RULE_REFINED_FLAGS: u8 = crate::kernel::VALUE_FLAG_NO_SCHEMARS;

    type Error = PathError;

    fn check(value: &str) -> Result<(), Self::Error> {
        #[cfg(all(feature = "verus", verus_keep_ghost))]
        {
            check_normal_relative_path_bytes(value.as_bytes())
        }
        #[cfg(not(all(feature = "verus", verus_keep_ghost)))]
        {
            let bytes = value.as_bytes();
            if bytes.is_empty() {
                return Err(PathError::Empty);
            }

            for (byte_offset, &byte) in bytes.iter().enumerate() {
                if byte == b'\\' || byte < 0x20 || byte == 0x7F {
                    return Err(PathError::ForbiddenByte { byte_offset, byte });
                }
            }

            if matches!(bytes, [b'/', ..])
                || matches!(bytes, [drive, b':', ..] if drive.is_ascii_alphabetic())
            {
                return Err(PathError::AbsoluteRoot);
            }

            for seg in bytes.split(|&b| b == b'/') {
                match seg {
                    b"" => return Err(PathError::EmptySegment),
                    b"." => return Err(PathError::CurrentSegment),
                    b".." => return Err(PathError::ParentSegment),
                    _ => {}
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use alloc::format;

    use super::*;

    mod normal_relative_path {
        mod predicate {
            mod check {
                mod str {
                    use super::super::super::super::{NormalRelativePath, PathError, Predicate};

                    #[test]
                    fn accepts_valid_relative_paths() {
                        assert_eq!(NormalRelativePath::check("a"), Ok(()));
                        assert_eq!(NormalRelativePath::check(".a"), Ok(()));
                        assert_eq!(NormalRelativePath::check("a."), Ok(()));
                        assert_eq!(NormalRelativePath::check("1:file"), Ok(()));
                        assert_eq!(NormalRelativePath::check("ab"), Ok(()));
                        assert_eq!(NormalRelativePath::check("my dir/file.txt"), Ok(()));
                        assert_eq!(NormalRelativePath::check("invoices/2026/receipt.pdf"), Ok(()));
                    }

                    #[test]
                    fn rejects_all_disallowed_classes() {
                        assert_eq!(NormalRelativePath::check(""), Err(PathError::Empty));
                        assert_eq!(
                            NormalRelativePath::check("a\\b"),
                            Err(PathError::ForbiddenByte { byte_offset: 1, byte: b'\\' })
                        );
                        assert_eq!(
                            NormalRelativePath::check("a\0b"),
                            Err(PathError::ForbiddenByte { byte_offset: 1, byte: 0 })
                        );
                        assert_eq!(
                            NormalRelativePath::check("a\x7fb"),
                            Err(PathError::ForbiddenByte { byte_offset: 1, byte: 0x7f })
                        );
                        assert_eq!(
                            NormalRelativePath::check("/etc/passwd"),
                            Err(PathError::AbsoluteRoot)
                        );
                        assert_eq!(
                            NormalRelativePath::check("C:foo"),
                            Err(PathError::AbsoluteRoot)
                        );
                        assert_eq!(NormalRelativePath::check("a//b"), Err(PathError::EmptySegment));
                        assert_eq!(NormalRelativePath::check("a/"), Err(PathError::EmptySegment));
                        assert_eq!(
                            NormalRelativePath::check("./a"),
                            Err(PathError::CurrentSegment)
                        );
                        assert_eq!(
                            NormalRelativePath::check("../a"),
                            Err(PathError::ParentSegment)
                        );
                    }
                }
            }
        }
    }

    mod path_error {
        mod display {
            mod fmt {
                use super::super::super::{PathError, format};

                #[test]
                fn formats_all_path_error_variants() {
                    assert_eq!(format!("{}", PathError::Empty), "path must not be empty");
                    assert_eq!(
                        format!("{}", PathError::ForbiddenByte { byte_offset: 3, byte: 0x0a }),
                        "forbidden path byte 0x0a at offset 3"
                    );
                    assert_eq!(
                        format!("{}", PathError::AbsoluteRoot),
                        "path must not start with `/` or a Windows drive prefix"
                    );
                    assert_eq!(
                        format!("{}", PathError::EmptySegment),
                        "path must not contain empty segments"
                    );
                    assert_eq!(
                        format!("{}", PathError::CurrentSegment),
                        "normalized path must not contain `.` segments"
                    );
                    assert_eq!(
                        format!("{}", PathError::ParentSegment),
                        "path must not contain `..` parent segments"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod proptests {
    use alloc::format;

    use super::*;

    mod normal_relative_path {
        mod predicate {
            mod check {
                mod str {
                    use proptest::prelude::*;
                    use proptest::string::string_regex;

                    use super::super::super::super::{
                        NormalRelativePath, PathError, Predicate, format,
                    };

                    proptest! {
                        #![proptest_config(proptest::test_runner::Config {
                            cases: 32,
                            failure_persistence: None,
                            ..proptest::test_runner::Config::default()
                        })]

                        #[test]
                        fn validates_all_path_classes(
                            [seg1, seg2] in proptest::array::uniform2(
                                string_regex("[a-zA-Z0-9_-]{1,8}").expect("valid segment pattern"),
                            ),
                            single in string_regex("[a-zA-Z0-9]").expect("valid alphanumeric"),
                            digit in string_regex("[0-9]").expect("valid digit pattern"),
                            drive in string_regex("[a-zA-Z]").expect("valid drive pattern"),
                            ctrl in 0_u8..0x20,
                        ) {
                            // Valid paths covering len==1, non-alpha first char with ':', alpha+non-':', multi-segment:
                            prop_assert_eq!(NormalRelativePath::check(&single), Ok(()));
                            let digit_colon = format!("{digit}:{seg1}");
                            prop_assert_eq!(NormalRelativePath::check(&digit_colon), Ok(()));
                            let alpha_pair = format!("{drive}{seg1}/{seg2}");
                            prop_assert_eq!(NormalRelativePath::check(&alpha_pair), Ok(()));
                            let with_space = format!("{seg1} {seg2}");
                            prop_assert_eq!(NormalRelativePath::check(&with_space), Ok(()));

                            // Empty:
                            prop_assert_eq!(NormalRelativePath::check(""), Err(PathError::Empty));

                            // Forbidden bytes (backslash, control < 0x20, DEL 0x7f):
                            let with_bs = format!("{seg1}\\{seg2}");
                            prop_assert_eq!(
                                NormalRelativePath::check(&with_bs),
                                Err(PathError::ForbiddenByte {
                                    byte_offset: seg1.len(),
                                    byte: b'\\',
                                })
                            );
                            let mut with_ctrl = seg1.clone();
                            with_ctrl.push(char::from(ctrl));
                            prop_assert_eq!(
                                NormalRelativePath::check(&with_ctrl),
                                Err(PathError::ForbiddenByte {
                                    byte_offset: seg1.len(),
                                    byte: ctrl,
                                })
                            );
                            let with_del = format!("{seg1}\x7f{seg2}");
                            prop_assert_eq!(
                                NormalRelativePath::check(&with_del),
                                Err(PathError::ForbiddenByte {
                                    byte_offset: seg1.len(),
                                    byte: 0x7f,
                                })
                            );

                            // Absolute root (Unix leading `/` and Windows drive `X:...`):
                            let unix_abs = format!("/{seg1}");
                            prop_assert_eq!(
                                NormalRelativePath::check(&unix_abs),
                                Err(PathError::AbsoluteRoot)
                            );
                            let win_abs = format!("{drive}:{seg1}");
                            prop_assert_eq!(
                                NormalRelativePath::check(&win_abs),
                                Err(PathError::AbsoluteRoot)
                            );

                            // Valid 2-byte dot-prefixed and trailing-dot segments:
                            prop_assert_eq!(NormalRelativePath::check(&format!(".{drive}")), Ok(()));
                            prop_assert_eq!(NormalRelativePath::check(&format!("{drive}.")), Ok(()));

                            // Empty, current, and parent segments:
                            let empty_seg = format!("{seg1}//{seg2}");
                            prop_assert_eq!(
                                NormalRelativePath::check(&empty_seg),
                                Err(PathError::EmptySegment)
                            );
                            let trailing_slash = format!("{seg1}/");
                            prop_assert_eq!(
                                NormalRelativePath::check(&trailing_slash),
                                Err(PathError::EmptySegment)
                            );
                            let cur_seg = format!("{seg1}/./{seg2}");
                            prop_assert_eq!(
                                NormalRelativePath::check(&cur_seg),
                                Err(PathError::CurrentSegment)
                            );
                            let par_seg = format!("{seg1}/../{seg2}");
                            prop_assert_eq!(
                                NormalRelativePath::check(&par_seg),
                                Err(PathError::ParentSegment)
                            );
                        }
                    }
                }
            }
        }
    }

    mod path_error {
        mod display {
            mod fmt {
                use proptest::prelude::*;

                use super::super::super::{PathError, format};

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 32,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn formats_every_variant_deterministically(
                        byte_offset in any::<usize>(),
                        byte in any::<u8>(),
                    ) {
                        prop_assert_eq!(format!("{}", PathError::Empty), "path must not be empty");
                        prop_assert_eq!(
                            format!("{}", PathError::ForbiddenByte { byte_offset, byte }),
                            format!("forbidden path byte 0x{byte:02x} at offset {byte_offset}")
                        );
                        prop_assert_eq!(
                            format!("{}", PathError::AbsoluteRoot),
                            "path must not start with `/` or a Windows drive prefix"
                        );
                        prop_assert_eq!(
                            format!("{}", PathError::EmptySegment),
                            "path must not contain empty segments"
                        );
                        prop_assert_eq!(
                            format!("{}", PathError::CurrentSegment),
                            "normalized path must not contain `.` segments"
                        );
                        prop_assert_eq!(
                            format!("{}", PathError::ParentSegment),
                            "path must not contain `..` parent segments"
                        );
                    }
                }
            }
        }
    }
}

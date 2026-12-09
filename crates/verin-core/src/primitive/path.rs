//! Path-traversal-safe relative path predicates (`NormalRelativePath`,
//! `RelativePath`).

use core::error::Error;
use core::fmt::{self, Display, Formatter};

use crate::kernel::Predicate;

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
    /// Path contained a `..` parent-directory traversal segment.
    ParentSegment,
}

impl Display for PathError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("path must not be empty"),
            Self::ForbiddenByte { byte_offset, byte } => {
                write!(f, "forbidden path byte 0x{byte:02x} at offset {byte_offset}")
            }
            Self::AbsoluteRoot => f.write_str("path must be relative, not absolute"),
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
/// `.` segments, and `..` traversal segments.
pub struct NormalRelativePath;

impl Predicate<str> for NormalRelativePath {
    type Error = PathError;

    fn check(value: &str) -> Result<(), Self::Error> {
        let bytes = value.as_bytes();
        if bytes.is_empty() {
            return Err(PathError::Empty);
        }

        for (byte_offset, &byte) in bytes.iter().enumerate() {
            if byte == b'\\' || byte < 0x20 || byte == 0x7F {
                return Err(PathError::ForbiddenByte { byte_offset, byte });
            }
        }

        if bytes[0] == b'/'
            || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        {
            return Err(PathError::AbsoluteRoot);
        }

        for segment in value.split('/') {
            if segment.is_empty() {
                return Err(PathError::EmptySegment);
            }
            if segment == "." {
                return Err(PathError::CurrentSegment);
            }
            if segment == ".." {
                return Err(PathError::ParentSegment);
            }
        }

        Ok(())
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
                        "path must be relative, not absolute"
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
                            seg1 in "[a-zA-Z0-9_-]{1,8}",
                            seg2 in "[a-zA-Z0-9_-]{1,8}",
                            single in "[a-zA-Z0-9]",
                            digit in "[0-9]",
                            drive in "[a-zA-Z]",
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

                            // Empty, current, and parent segments:
                            let empty_seg = format!("{seg1}//{seg2}");
                            prop_assert_eq!(
                                NormalRelativePath::check(&empty_seg),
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
                            "path must be relative, not absolute"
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

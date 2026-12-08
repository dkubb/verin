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

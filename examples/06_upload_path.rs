//! Path-traversal-safe relative upload path (`UploadPath`).
//!
//! Least-power choice: `normal_relative_path` rejects empty strings, Unix/Windows
//! absolute roots, drive prefixes, UNC paths, backslashes, control/NUL bytes,
//! empty segments, `.` segments, and `..` parent traversal — with zero regex
//! and zero filesystem syscalls.

use std::path::{Path, PathBuf};

/// Normalized relative file path safe to join under a tenant upload root.
///
/// Also demonstrates `widens_to(RelativePath)` when passing to APIs that accept
/// non-normalized `.` segments.
#[verin::domain(normal_relative_path, borrowed = UploadPathRef)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UploadPath(String);

/// Join an already-verified relative path beneath a trusted storage directory.
fn resolve_object_path(tenant_root: &Path, upload: UploadPathRef<'_>) -> PathBuf {
    tenant_root.join(upload.as_str())
}

fn main() {
    let clean = UploadPath::try_from("invoices/2026/receipt.pdf").unwrap();
    let full = resolve_object_path(Path::new("/var/data/tenant-42"), clean.as_domain_ref());
    assert_eq!(
        full,
        PathBuf::from("/var/data/tenant-42/invoices/2026/receipt.pdf")
    );

    // Rejects parent traversal, Unix roots, Windows drives, and NUL bytes:
    assert_eq!(
        UploadPath::try_from("../etc/passwd").unwrap_err(),
        UploadPathError::ParentSegment
    );
    assert_eq!(
        UploadPath::try_from("/etc/passwd").unwrap_err(),
        UploadPathError::AbsoluteRoot
    );
    assert_eq!(
        UploadPath::try_from("C:\\Windows\\system.ini").unwrap_err(),
        UploadPathError::ForbiddenByte {
            byte_offset: 2,
            byte: b'\\',
        }
    );
    assert_eq!(
        UploadPath::try_from("./receipt.pdf").unwrap_err(),
        UploadPathError::CurrentSegment
    );
}

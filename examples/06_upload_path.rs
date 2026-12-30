//! Normalized relative upload path without `..` segments (`UploadPath`).
//!
//! Least-power choice: `normal_relative_path` rejects empty strings, Unix/Windows
//! absolute roots, drive prefixes, UNC paths, backslashes, control/NUL bytes,
//! empty segments, `.` segments, and `..` parent segments — with zero regex
//! and zero filesystem syscalls.

use std::path::{Path, PathBuf};

/// Normalized relative file path without roots or `..` segments.
///
/// This check inspects only the path text. If the upload root may contain
/// symbolic links, verify symlink containment separately before opening the
/// joined path.
///
/// Generates zero-allocation `UploadPathRef<'a>` via `borrowed = UploadPathRef`.
#[verin::domain(normal_relative_path, borrowed = UploadPathRef)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UploadPath(String);

/// Join an already-verified relative path beneath a storage directory that
/// contains no symbolic links escaping the root.
fn resolve_object_path(tenant_root: &Path, upload: UploadPathRef<'_>) -> PathBuf {
    tenant_root.join(upload.as_str())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let clean = UploadPath::try_from("invoices/2026/receipt.pdf")?;
    let full = resolve_object_path(Path::new("/var/data/tenant-42"), clean.as_domain_ref());
    assert_eq!(full, PathBuf::from("/var/data/tenant-42/invoices/2026/receipt.pdf"));

    // Rejects `..` parent segments, Unix roots, Windows drives, and NUL bytes:
    assert_eq!(UploadPath::try_from("../etc/passwd"), Err(UploadPathError::ParentSegment));
    assert_eq!(UploadPath::try_from("/etc/passwd"), Err(UploadPathError::AbsoluteRoot));
    assert_eq!(
        UploadPath::try_from("C:\\Windows\\system.ini"),
        Err(UploadPathError::ForbiddenByte { byte_offset: 2, byte: b'\\' })
    );
    assert_eq!(UploadPath::try_from("./receipt.pdf"), Err(UploadPathError::CurrentSegment));
    Ok(())
}

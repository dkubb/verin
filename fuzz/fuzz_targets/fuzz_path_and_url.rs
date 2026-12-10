#![no_main]

use libfuzzer_sys::fuzz_target;
use verin::{
    HTTP_URL_MAX_LEN, NormalRelativePath, Predicate, UUID_STR_LEN, parse_http_url,
    parse_uuid_version,
};

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = core::str::from_utf8(data) {
        if NormalRelativePath::check(s).is_ok() {
            assert!(!s.is_empty());
            assert!(!s.starts_with('/'));
            assert!(!s.contains('\\'));
            assert!(!s.bytes().any(|b| b < 0x20 || b == 0x7F));
            assert!(!s.split('/').any(|seg| seg.is_empty() || seg == "." || seg == ".."));
        }
        if let Ok(refined) = parse_http_url(s) {
            let url = refined.as_inner();
            let as_str = url.as_str();
            assert!(as_str.len() <= HTTP_URL_MAX_LEN);
            assert!(url.scheme() == "http" || url.scheme() == "https");
            assert!(url.username().is_empty() && url.password().is_none());
            assert!(url.host_str().is_some_and(|h| !h.is_empty()));
        }
        if let Ok(v4) = parse_uuid_version::<4>(s) {
            assert_eq!(s.len(), UUID_STR_LEN);
            assert_eq!(v4.as_inner().get_variant(), uuid::Variant::RFC4122);
            assert_eq!(v4.as_inner().get_version_num(), 4);
        }
        if let Ok(v7) = parse_uuid_version::<7>(s) {
            assert_eq!(s.len(), UUID_STR_LEN);
            assert_eq!(v7.as_inner().get_variant(), uuid::Variant::RFC4122);
            assert_eq!(v7.as_inner().get_version_num(), 7);
        }
    }
});

//! Hardened outbound webhook destination (`WebhookUrl`).
//!
//! Least-power choice: `http_url` caps both raw ingress AND post-parse canonical
//! URL length at 2,048 bytes (blocking percent-encoding / punycode expansion
//! DoS), requires an `http` or `https` scheme with a host, and forbids embedded
//! credentials (`user:pass@`) and fragments (`#...`).

use url::Url;

/// Validated outbound webhook endpoint URL (`http`/`https`, <= 2,048 bytes).
#[verin::domain(http_url)]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WebhookUrl(Url);

/// Extract the verified host name for outbound allowlist logging.
fn target_host(url: &WebhookUrl) -> &str {
    // `http_url` guarantees a non-empty host on every constructed value.
    url.as_inner().host_str().expect("http_url guarantees host")
}

fn main() {
    let hook: WebhookUrl = "https://hooks.example.com/v1/orders".parse().unwrap();
    assert_eq!(target_host(&hook), "hooks.example.com");

    // Rejects non-HTTP schemes, embedded credentials, fragments, and >2048B URLs:
    assert_eq!(
        "javascript:alert(1)".parse::<WebhookUrl>().unwrap_err(),
        WebhookUrlError::UnsupportedScheme
    );
    assert_eq!(
        "https://admin:secret@example.com/hook"
            .parse::<WebhookUrl>()
            .unwrap_err(),
        WebhookUrlError::HasUserinfo
    );
    assert_eq!(
        "https://example.com/hook#section"
            .parse::<WebhookUrl>()
            .unwrap_err(),
        WebhookUrlError::HasFragment
    );
}

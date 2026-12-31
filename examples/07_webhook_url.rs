//! Bounded outbound webhook destination (`WebhookUrl`).
//!
//! Least-power choice: `http_url` limits both raw input AND post-parse canonical
//! URL length to 2,048 bytes (rejecting percent-encoding or punycode expansion
//! past the limit), requires an `http` or `https` scheme with a host, and forbids
//! embedded credentials (`user:pass@`) and fragments (`#...`).

use url::Url;

/// Validated outbound webhook endpoint URL (`http`/`https`, <= 2,048 bytes).
#[verin::domain(http_url)]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WebhookUrl(Url);

/// Extract the verified host name for outbound allowlist logging.
fn target_host(url: &WebhookUrl) -> &str {
    url.host_str()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let hook: WebhookUrl = "https://hooks.example.com/v1/orders".parse()?;
    assert_eq!(target_host(&hook), "hooks.example.com");

    // Rejects non-HTTP schemes, embedded credentials, fragments, and >2048B URLs:
    assert_eq!(
        "javascript:alert(1)".parse::<WebhookUrl>(),
        Err(WebhookUrlError::UnsupportedScheme)
    );
    assert_eq!(
        "https://admin:secret@example.com/hook".parse::<WebhookUrl>(),
        Err(WebhookUrlError::HasUserinfo)
    );
    assert_eq!(
        "https://example.com/hook#section".parse::<WebhookUrl>(),
        Err(WebhookUrlError::HasFragment)
    );
    Ok(())
}

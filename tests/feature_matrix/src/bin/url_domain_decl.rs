#![forbid(unsafe_code)]

use url::Url;

#[verin::domain(http_url)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Webhook(Url);

fn main() {
    let _ = core::any::type_name::<Webhook>();
}

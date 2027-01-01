#![forbid(unsafe_code)]

use url::Url;

#[verin::domain(http_url)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Webhook(Url);

fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

fn main() {
    assert_serde::<Webhook>();
}

use url::Url;

#[verin::domain(len(0..=4), distinct, no_proptest, no_schemars)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawUrls(Vec<Url>);

fn main() {}

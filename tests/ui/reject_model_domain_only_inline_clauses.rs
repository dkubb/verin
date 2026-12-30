//! Compile-fail UI test: domain-only clauses on `#[verin::model]` fields must
//! produce actionable diagnostics pointing to `#[verin::domain(...)]` newtypes.

#[verin::model]
#[derive(Debug)]
pub struct BadUrl {
    #[verin(http_url)]
    u: String,
}

#[verin::model]
#[derive(Debug)]
pub struct BadUuid {
    #[verin(uuid_v4)]
    id: String,
}

#[verin::model]
#[derive(Debug)]
pub struct BadDecimal {
    #[verin(0.00..=9.99, max_scale = 2)]
    amount: f64,
}

#[verin::model]
#[derive(Debug)]
pub struct BadDuration {
    #[verin(250ms..=30s)]
    timeout: core::time::Duration,
}

#[verin::model]
#[derive(Debug)]
pub struct BadMultiClause {
    #[verin(len(1..=5), distinct)]
    items: Vec<u8>,
}

fn main() {}

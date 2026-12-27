#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawDateModel {
    day: chrono::NaiveDate,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawDecimalModel {
    amount: rust_decimal::Decimal,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawUuidModel {
    id: uuid::Uuid,
}

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawUrlModel {
    link: url::Url,
}

fn main() {}

//! Compile-pass UI test: `#[verin::domain]` accepts a user
//! `#[derive(serde::Serialize)]` when `verin` omits its own `Serialize` impl
//! (`no_serde`, `manual_serde`, or an inactive `serde_cfg(...)`).

#[verin::domain(0..=9, no_serde)]
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct NoSerde(u8);

#[verin::domain(0..=9, manual_serde)]
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct ManualSerde(u8);

impl<'de> serde::Deserialize<'de> for ManualSerde {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = <u8 as serde::Deserialize>::deserialize(deserializer)?;
        ManualSerde::try_new(value).map_err(serde::de::Error::custom)
    }
}

#[verin::domain(0..=9, serde_cfg(any()))]
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct InactiveSerdeCfg(u8);

#[verin::domain(chars(1..=8), no_serde)]
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct NoSerdeLabel(String);

fn main() {
    let no_serde = NoSerde::try_new(3).unwrap();
    assert_eq!(serde_json::to_string(&no_serde).unwrap(), "3");

    let manual = ManualSerde::try_new(7).unwrap();
    let json = serde_json::to_string(&manual).unwrap();
    assert_eq!(json, "7");
    let round_trip: ManualSerde = serde_json::from_str(&json).unwrap();
    assert_eq!(round_trip, manual);

    let inactive = InactiveSerdeCfg::try_new(5).unwrap();
    assert_eq!(serde_json::to_string(&inactive).unwrap(), "5");

    let label = NoSerdeLabel::try_new(String::from("ok")).unwrap();
    assert_eq!(serde_json::to_string(&label).unwrap(), "\"ok\"");
}

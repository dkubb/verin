//! Characterization of known bug BH-7: a domain that opts out of verin's
//! generated `serde` impls (`no_serde`, `manual_serde`, or an inactive
//! `serde_cfg(...)`) and derives its own `Serialize` compiled on 01141cb with
//! `verin/serde` enabled. Since commit c0f66ad1 (PR #41) it is refused with
//! "already implements `Serialize`", although verin implements no `Serialize`
//! for it. The refusal fires during macro expansion, so the output is the same
//! with and without `verin/serde`. The fix for BH-7 moves these cases to
//! `tests/ui/pass` and deletes this fixture and its `.stderr`.

#[verin::domain(0..=9, no_serde)]
#[derive(Debug, serde::Serialize)]
pub struct NoSerde(u8);

#[verin::domain(0..=9, manual_serde)]
#[derive(Debug, serde::Serialize)]
pub struct ManualSerde(u8);

impl<'de> serde::Deserialize<'de> for ManualSerde {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = <u8 as serde::Deserialize>::deserialize(deserializer)?;
        ManualSerde::try_new(value).map_err(serde::de::Error::custom)
    }
}

#[verin::domain(0..=9, serde_cfg(any()))]
#[derive(Debug, serde::Serialize)]
pub struct InactiveSerdeCfg(u8);

fn main() {}

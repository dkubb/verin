use std::collections::BTreeMap;

use verin::{ClosedSet, TotalMap};

#[verin::closed_set(no_schemars)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Alpha,
    Beta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, verin::Value)]
pub enum ManualSlot {
    Left,
    Right,
}

impl ClosedSet for ManualSlot {
    const COUNT: usize = 2;

    fn members() -> &'static [Self] {
        &[Self::Left, Self::Right]
    }

    fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

#[verin::domain(len(1..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rows<K: ClosedSet>(Vec<TotalMap<K, u8>>);

#[verin::domain(len_entries(1..=2))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table<K: ClosedSet>(BTreeMap<String, TotalMap<K, u8>>);

#[verin::model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    rows: Rows<Slot>,
    manual_rows: Rows<ManualSlot>,
    table: Table<Slot>,
}

fn main() {
    let r1 = Rows::<Slot>::try_new(vec![TotalMap::from_fn(|s| match s {
        Slot::Alpha => 1,
        Slot::Beta => 2,
    })])
    .unwrap();
    let r2 = Rows::<ManualSlot>::try_new(vec![TotalMap::from_fn(|s| match s {
        ManualSlot::Left => 3,
        ManualSlot::Right => 4,
    })])
    .unwrap();
    let mut raw_table = BTreeMap::new();
    raw_table.insert(String::from("k"), r1.as_inner()[0].clone());
    let t = Table::<Slot>::try_new(raw_table).unwrap();
    let env = Envelope::new(r1, r2, t);
    assert_eq!(env.rows().as_inner().len(), 1);

    #[cfg(feature = "schemars")]
    {
        let _ = schemars::schema_for!(Rows<Slot>);
        let _ = schemars::schema_for!(Rows<ManualSlot>);
        let _ = schemars::schema_for!(Table<Slot>);
        let _ = schemars::schema_for!(Envelope);
    }
}

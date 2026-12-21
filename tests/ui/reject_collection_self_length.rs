struct RowLimits<T>(std::marker::PhantomData<T>);
struct TableLimits<T>(std::marker::PhantomData<T>);

impl<T: verin::Value> RowLimits<Rows<T>> {
    const N: usize = size_of::<T>();
}

impl<T: verin::Value> TableLimits<Table<T>> {
    const N: usize = size_of::<T>();
}

#[verin::domain(len(RowLimits::<Self>::N..=RowLimits::<Self>::N))]
#[derive(Debug)]
struct Rows<T: verin::Value = u8>(Vec<T>);

#[verin::domain(len_entries(TableLimits::<Self>::N..=TableLimits::<Self>::N))]
#[derive(Debug)]
struct Table<T: verin::Value = u8>(std::collections::BTreeMap<u8, T>);

fn main() {}

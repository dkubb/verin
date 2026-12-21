use core::cell::Cell;

type Kids<T> = Vec<(Cell<T>, Tree<T>)>;

#[derive(verin::Value)]
#[verin_value_bounds(T)]
struct Tree<T>(T, Kids<T>);

fn main() {}

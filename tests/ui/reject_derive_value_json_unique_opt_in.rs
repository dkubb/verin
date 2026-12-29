//! Types using `#[derive(verin::Value)]` receive the conservative `false`
//! JSON-uniqueness defaults and cannot supply a second `impl verin::Value` to
//! opt in.

#[derive(verin::Value)]
struct CustomSign(u8);

impl verin::Value for CustomSign {
    const __VERIN_JSON_UNIQUE: bool = true;
}

fn main() {}

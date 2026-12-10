fn main() {
    let _ = verin::Refined::<u32, verin::UuidVersion<7>>::try_new(1);
}

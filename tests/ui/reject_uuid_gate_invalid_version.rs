fn main() {
    let _ = verin::Refined::<::uuid::Uuid, verin::UuidVersion<2>>::try_new(::uuid::Uuid::nil());
}

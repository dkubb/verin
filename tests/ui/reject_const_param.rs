type Byte = u8;

#[verin::domain(1..=100, const_param(u8))]
#[derive(Debug)]
struct Percent(Byte);

#[verin::domain(1..=4, const_param(i16))]
#[derive(Debug)]
struct Narrow(i8);

#[verin::domain(-4..=4, const_param(i8))]
#[derive(Debug)]
struct NonZero(core::num::NonZeroI8);

const _: Percent = Percent::const_new::<0u8>();
const _: Percent = Percent::const_new::<101u8>();
const _: Narrow = Narrow::const_new::<257i16>();
const _: NonZero = NonZero::const_new::<0i8>();

fn main() {}

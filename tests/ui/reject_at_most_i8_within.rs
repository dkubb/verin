use verin::{AtMost, Refined, Within};

fn main() {
    let source = Refined::<i8, AtMost<3>>::try_new(i8::MIN).unwrap();
    let _: Refined<i8, Within<-127, 3>> = source.weaken();
}

use verin::{AtLeast, AtMost, Refined};

fn main() {
    let source = Refined::<i8, AtMost<3>>::try_new(i8::MIN).unwrap();
    let _: Refined<i8, AtLeast<-127>> = source.weaken();
}

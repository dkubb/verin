struct ImpossiblePred;

impl verin::Predicate<i32> for ImpossiblePred {
    type Error = ();

    fn check(_: &i32) -> Result<(), ()> {
        Err(())
    }
}

impl verin::__private::Implies<i32, ImpossiblePred> for verin::Within<0, 10> {
    type EdgeGate = verin::__private::IndexGate<1>;
}

fn main() {}

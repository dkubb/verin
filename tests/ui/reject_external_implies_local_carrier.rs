#[derive(Debug, Clone, Copy, verin::Value)]
struct MyReq;

impl verin::Predicate<MyReq> for verin::NonEmpty {
    type Error = ();

    fn check(_: &MyReq) -> Result<(), ()> {
        Ok(())
    }
}

impl verin::__private::Implies<MyReq, verin::NonEmpty> for verin::NonEmpty {
    type EdgeGate = verin::__private::IndexGate<1>;
}

fn main() {}

mod domain {
    #[verin::model]
    #[derive(Debug)]
    pub struct Window {
        #[verin(0..=100)]
        lo: u8,
        #[verin(0..=100)]
        hi: u8,
    }
}

fn main() {
    let mut w = domain::Window::try_new(1, 2).expect("valid");
    w.lo = 99;
}

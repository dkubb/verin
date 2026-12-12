use core::cell::RefCell;

thread_local! {
    static LEAKED: RefCell<Option<LeakySpan>> = const { RefCell::new(None) };
}

#[verin::model]
#[verin::check(BadOrder, "start must be <= end", |s: &Self| {
    LEAKED.with(|slot| *slot.borrow_mut() = Some(*s));
    *s.start() <= *s.end()
})]
#[derive(Debug, Copy, PartialEq, Eq)]
struct LeakySpan {
    #[verin(1..=10)]
    start: u8,
    #[verin(1..=10)]
    end: u8,
}

impl Clone for LeakySpan {
    fn clone(&self) -> Self {
        *self
    }
}

fn main() {
    let _ = LeakySpan::try_new(7, 1);
}

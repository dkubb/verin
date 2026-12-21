#[verin::domain(-4..=-1)]
#[derive(Debug, Clone, Copy)]
struct Target(i8);

#[verin::domain(-3..=0, widens_to(Target))]
#[derive(Debug, Clone, Copy)]
struct Source(i8);

fn main() {
    let _ = Source::const_new::<0>().widen();
}

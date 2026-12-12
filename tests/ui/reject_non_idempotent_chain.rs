use verin::{Chain, Normalize, NormalizeNfc, ToAsciiLowercase, ToAsciiUppercase};

fn run_norm<N: Normalize<String>>(s: String) -> String {
    N::normalize(s)
}

fn main() {
    let _ = run_norm::<Chain<NormalizeNfc, ToAsciiLowercase>>(String::from("H\u{0331}"));
    let _ = run_norm::<Chain<NormalizeNfc, ToAsciiUppercase>>(String::from("i\u{0307}"));
    let _ = run_norm::<Chain<ToAsciiLowercase, NormalizeNfc>>(String::from("\u{212a}"));
    let _ = run_norm::<Chain<ToAsciiUppercase, NormalizeNfc>>(String::from("a"));
}

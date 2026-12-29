const ZERO: usize = 0;
const ONE: usize = 1;
const TWO: usize = 2;
const FIVE: usize = 5;

#[verin::domain(each_char('é'), each_char('猫'), non_empty)]
#[derive(Debug)]
struct DisjointNonAscii(String);

#[verin::domain(each_char('é'), each_char('猫'), chars(ONE..=2))]
#[derive(Debug)]
struct DisjointNonAsciiNamed(String);

#[verin::domain(each_char('é'), each_char('猫'), chars(1..=TWO))]
#[derive(Debug)]
struct DisjointNonAsciiNamedUpperValid(String);

#[verin::domain(each_char('é'), each_char('猫'), chars(FIVE..=3))]
#[derive(Debug)]
struct DisjointNonAsciiInverted(String);

#[verin::domain(each_char('é'), each_char('猫'), chars(ONE..=0))]
#[derive(Debug)]
struct DisjointNonAsciiNamedLowerInverted(String);

#[verin::domain(each_char('é'), each_char('猫'), chars(1..=ZERO))]
#[derive(Debug)]
struct DisjointNonAsciiNamedUpperInverted(String);

#[verin::domain(each_char('é'), each_char('猫'), bytes(1..=ZERO))]
#[derive(Debug)]
struct DisjointNonAsciiBytesNamedUpperInverted(String);

#[verin::domain(each_char('é'), each_char('猫'), chars(1..=0))]
#[derive(Debug)]
struct DisjointNonAsciiLitInverted(String);

fn main() {}

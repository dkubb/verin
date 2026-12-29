#[verin::domain(normal_relative_path, each_char('/' | 'é'), each_char('/' | '猫'))]
#[derive(Debug)]
struct PathDisjointNonAsciiSlashOnly(String);

fn main() {}

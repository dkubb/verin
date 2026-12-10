#[verin::domain(uuid_v4)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestId(::uuid::Uuid);

#[verin::domain(uuid_v7)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderId(::uuid::Uuid);

fn main() {
    let req: RequestId = "550e8400-e29b-41d4-a716-446655440000".parse().unwrap();
    let ord: OrderId = "0195f1a2-0000-7000-8000-000000000007".parse().unwrap();
    assert_eq!(req.as_inner().get_version_num(), 4);
    assert_eq!(ord.as_inner().get_version_num(), 7);
}

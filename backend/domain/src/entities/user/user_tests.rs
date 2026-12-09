use super::*;
use crate::Error;

#[test]
fn user_public_drops_admin() {
    let user = User {
        id: UserId::from(1i32),
        name: "Doe".into(),
        firstname: "John".into(),
        avatar: Some("http://example.com/a.png".into()),
        is_admin: true,
    };
    let pub_ = UserPublic::from(user);
    let json = serde_json::to_string(&pub_).unwrap();
    assert!(!json.contains("is_admin"));
    assert!(json.contains("\"name\":\"Doe\""));
    assert!(json.contains("\"firstname\":\"John\""));
}

#[test]
fn user_id_check_owner_same() {
    let id = UserId::from(42i32);
    assert!(id.check_owner(UserId::from(42i32), "nope".into()).is_ok());
}

#[test]
fn user_id_check_owner_different() {
    let id = UserId::from(42i32);
    let err = id
        .check_owner(UserId::from(43i32), "not your resource".into())
        .unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)));
}

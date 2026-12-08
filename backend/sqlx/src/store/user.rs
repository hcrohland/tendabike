use sqlx::FromRow;

use crate::{SqlxConn, into_domain};
use tb_domain::{TbResult, User, UserId};

/// The domain `User`'s row shape: the `users` table's five base columns —
/// the onboarding status is not here: it lives on the driver user tables
/// (spec #1131's amendment, ADR-0022: physical placement follows logical
/// ownership), read and written through the per-driver store seam.
#[derive(Clone, Debug, FromRow)]
struct DbUser {
    id: i32,
    name: String,
    firstname: String,
    is_admin: bool,
    avatar: Option<String>,
}

impl From<User> for DbUser {
    fn from(value: User) -> Self {
        let User {
            id,
            name,
            firstname,
            avatar,
            is_admin,
        } = value;
        Self {
            id: id.into(),
            name,
            firstname,
            avatar,
            is_admin,
        }
    }
}

impl From<DbUser> for User {
    fn from(value: DbUser) -> Self {
        let DbUser {
            id,
            name,
            firstname,
            avatar,
            is_admin,
        } = value;
        Self {
            id: id.into(),
            name,
            firstname,
            avatar,
            is_admin,
        }
    }
}

#[async_trait::async_trait]
impl<'c> tb_domain::UserStore for SqlxConn<'c> {
    async fn user_get(&mut self, uid: UserId) -> TbResult<User> {
        sqlx::query_as!(
            DbUser,
            "SELECT id, name, firstname, is_admin, avatar FROM users WHERE id = $1",
            i32::from(uid)
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn user_create(
        &mut self,
        firstname_: &str,
        lastname: &str,
        avatar_: &Option<String>,
    ) -> TbResult<User> {
        // The first user of an empty database gets the admin seat (spec
        // #905). The emptiness check and the insert are one statement, and
        // the `pg_advisory_xact_lock` serializes concurrent creates for the
        // duration of the transaction: a racing create blocks until this
        // transaction ends, then sees the committed row and is not the
        // first — no check-then-insert race.
        //
        // The insert touches only the users table's base columns: the
        // onboarding status lives on the driver user tables (spec #1131's
        // amendment), where the login upsert's driver-row create picks up
        // pending from the column default.
        sqlx::query_as!(
            DbUser,
            "WITH first AS (SELECT pg_advisory_xact_lock(9050001))
             INSERT INTO users (firstname, name, is_admin, avatar)
             SELECT $1, $2, NOT EXISTS (SELECT 1 FROM users), $3
             FROM first
             RETURNING id, name, firstname, is_admin, avatar",
            firstname_,
            lastname,
            avatar_ as _
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn user_update(
        &mut self,
        uid: &UserId,
        firstname_: &str,
        lastname: &str,
        avatar_: &Option<String>,
    ) -> TbResult<User> {
        sqlx::query_as!(
            DbUser,
            "UPDATE users
             SET firstname = $2, name = $3, avatar = $4
             WHERE id = $1
             RETURNING id, name, firstname, is_admin, avatar",
            i32::from(*uid),
            firstname_,
            lastname,
            avatar_ as _
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn user_delete(&mut self, user: &UserId) -> TbResult<usize> {
        let result = sqlx::query!("DELETE FROM users WHERE id = $1", i32::from(*user))
            .execute(&mut **self.inner())
            .await
            .map_err(into_domain)?;

        Ok(result.rows_affected() as usize)
    }

    async fn user_setadmin(&mut self, uid: &UserId, is_admin: bool) -> TbResult<User> {
        sqlx::query_as!(
            DbUser,
            "UPDATE users
             SET is_admin = $2
             WHERE id = $1
             RETURNING id, name, firstname, is_admin, avatar",
            i32::from(*uid),
            is_admin
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_db_roundtrip_preserves_fields() {
        let user = User {
            id: UserId::from(7),
            name: "Bike".to_string(),
            firstname: "Tenda".to_string(),
            avatar: Some("pic.png".to_string()),
            is_admin: false,
        };
        let db = DbUser::from(user);
        assert_eq!(db.id, 7);
        assert_eq!(db.name, "Bike");
        assert_eq!(db.firstname, "Tenda");
        assert_eq!(db.avatar.as_deref(), Some("pic.png"));
        assert!(!db.is_admin);
        let back = User::from(db);
        assert_eq!(back.id, UserId::from(7));
        assert_eq!(back.name, "Bike");
        assert_eq!(back.firstname, "Tenda");
        assert_eq!(back.avatar.as_deref(), Some("pic.png"));
        assert!(!back.is_admin);
    }
}

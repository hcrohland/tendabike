use sqlx::FromRow;

use crate::{SqlxConn, into_domain};
use tb_domain::{TbResult, User, UserId};

/// The domain `User`'s row shape: the `users` table minus the
/// `onboarding_status` column — the provider-owned lifecycle state (spec
/// #1131, ADR-0022), read and written through the [`ProviderStore`] seam
/// below, never through the domain user store.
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
        // `onboarding_status` takes the literal 0 (pending) — the
        // provider-owned lifecycle's initial state (spec #1131, ADR-0022).
        // The issue's wording ("the column default carries pending") would
        // need a migration flipping the schema default (the column's
        // DEFAULT 99 is the pre-feature backfill value), and this change
        // carries no migration — so the insert states the initial value
        // explicitly, and the provider seam owns every later transition.
        sqlx::query_as!(
            DbUser,
            "WITH first AS (SELECT pg_advisory_xact_lock(9050001))
             INSERT INTO users (firstname, name, is_admin, avatar, onboarding_status)
             SELECT $1, $2, NOT EXISTS (SELECT 1 FROM users), $3, 0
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

/// The provider-owned onboarding status seam (spec #1131, ADR-0022): the
/// `users.onboarding_status` row — provider-agnostic SQL on the users table
/// (the lifecycle is provider-owned; the column is not). The status type is
/// the provider crate's (the domain's `User` loses the field); the encoding
/// is the column's integer encoding, unchanged — no migration.
#[async_trait::async_trait]
impl<'c> tb_provider::ProviderStore for SqlxConn<'c> {
    async fn user_get_onboarding_status(
        &mut self,
        user: UserId,
    ) -> TbResult<tb_provider::OnboardingStatus> {
        let status: i32 = sqlx::query_scalar!(
            "SELECT onboarding_status FROM users WHERE id = $1",
            i32::from(user)
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)?;
        // An unknown encoding is a bad request (the same contract the
        // domain's status type carried); a missing user is a `NotFound`
        // (the `into_domain` mapping above).
        tb_provider::OnboardingStatus::try_from(status)
    }

    async fn user_set_onboarding_status(
        &mut self,
        user: UserId,
        status: tb_provider::OnboardingStatus,
    ) -> TbResult<()> {
        sqlx::query!(
            "UPDATE users SET onboarding_status = $2 WHERE id = $1",
            i32::from(user),
            i32::from(status)
        )
        .execute(&mut **self.inner())
        .await
        .map_err(into_domain)?;
        Ok(())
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

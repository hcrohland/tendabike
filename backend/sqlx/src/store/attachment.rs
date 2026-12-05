use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{SqlxConn, into_domain, vec_into};
use tb_domain::{Attachment, PartId, PartStore, PartTypeId, Position, TbResult};

#[derive(Clone, Debug, PartialEq, FromRow)]
struct DbAttachment {
    part_id: i32,
    attached: OffsetDateTime,
    gear: i32,
    /// Frozen column (a later ticket drops it): the domain never reads it;
    /// the conversion writes a placeholder, and `attachment_create` binds the
    /// derived parent type instead.
    hook: i32,
    position: Option<String>,
    detached: OffsetDateTime,
    usage: Uuid,
}

impl From<Attachment> for DbAttachment {
    fn from(value: Attachment) -> Self {
        let Attachment {
            part_id,
            attached,
            gear,
            position,
            detached,
            usage,
        } = value;
        Self {
            part_id: part_id.into(),
            attached,
            gear: gear.into(),
            hook: 0,
            position: Some(position.to_string()),
            detached,
            usage: usage.into(),
        }
    }
}
impl From<DbAttachment> for Attachment {
    fn from(value: DbAttachment) -> Self {
        let DbAttachment {
            part_id,
            attached,
            gear,
            hook: _,
            position,
            detached,
            usage,
        } = value;
        Self {
            part_id: part_id.into(),
            attached,
            gear: gear.into(),
            position: position
                .as_deref()
                .and_then(|s| s.parse().ok())
                .unwrap_or(Position::Single),
            detached,
            usage: usage.into(),
        }
    }
}

#[async_trait::async_trait]
impl<'c> tb_domain::AttachmentStore for SqlxConn<'c> {
    async fn attachment_create(&mut self, att: Attachment) -> TbResult<Attachment> {
        // The hook column is frozen (a later ticket drops it): it carries the
        // row's parent type at its slot, derived from the part's type.
        let hook = self
            .partid_get_part(att.part_id)
            .await?
            .what
            .parent_at(att.position)?;
        let att: DbAttachment = att.into();
        sqlx::query_as!(
            DbAttachment,
            "INSERT INTO attachments (part_id, attached, gear, hook, position, detached, usage)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             RETURNING *",
            att.part_id,
            att.attached,
            att.gear,
            i32::from(hook),
            att.position,
            att.detached,
            att.usage
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn attachment_delete(&mut self, att: Attachment) -> TbResult<Attachment> {
        let att: DbAttachment = att.into();
        sqlx::query_as!(
            DbAttachment,
            "DELETE FROM attachments
             WHERE part_id = $1 AND attached = $2
             RETURNING *",
            att.part_id,
            att.attached
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn attachment_get_by_gear_and_time(
        &mut self,
        act_gear: PartId,
        start: OffsetDateTime,
    ) -> TbResult<Vec<Attachment>> {
        sqlx::query_as!(
            DbAttachment,
            "SELECT * FROM attachments
             WHERE gear = $1
               AND attached <= $2
               AND (detached IS NULL OR detached > $2)",
            i32::from(act_gear),
            start
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(vec_into)
    }

    async fn attachments_all_by_part(&mut self, id: PartId) -> TbResult<Vec<Attachment>> {
        sqlx::query_as!(
            DbAttachment,
            "SELECT * FROM attachments
             WHERE part_id = $1",
            i32::from(id)
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(vec_into)
    }

    async fn attachment_get_by_part_and_time(
        &mut self,
        pid: PartId,
        time: OffsetDateTime,
    ) -> TbResult<Option<Attachment>> {
        sqlx::query_as!(
            DbAttachment,
            "SELECT * FROM attachments
             WHERE part_id = $1
               AND attached <= $2
               AND detached > $2
             FOR UPDATE",
            i32::from(pid),
            time
        )
        .fetch_optional(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(|a| a.map(Into::into))
    }

    async fn assembly_get_by_types_gear_position_and_time(
        &mut self,
        types: Vec<tb_domain::PartTypeId>,
        gear_: PartId,
        position: Position,
        time: OffsetDateTime,
    ) -> TbResult<Vec<Attachment>> {
        let types_i32: Vec<i32> = vec_into(types);
        // A single slot on the anchor means the anchor is loose (top-level):
        // its subparts may sit in any slot. A sided anchor takes its own slot
        // plus the single-slot subparts (a hub on a wheel).
        sqlx::query_as!(
            DbAttachment,
            "SELECT a.* FROM attachments a
             INNER JOIN parts p ON p.id = a.part_id AND p.what = ANY($1)
             WHERE a.gear = $2
               AND ($3 = 'single' OR a.position = $3 OR a.position = 'single')
               AND a.attached <= $4
               AND a.detached > $4
             ORDER BY a.position
             FOR UPDATE",
            &types_i32 as _,
            i32::from(gear_),
            position.to_string(),
            time
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(vec_into)
    }

    async fn attachment_find_part_of_type_at_position_and_time(
        &mut self,
        what_: PartTypeId,
        gear_: PartId,
        position_: Position,
        time_: OffsetDateTime,
    ) -> TbResult<Option<Attachment>> {
        let what_: i32 = what_.into();
        let gear_: i32 = gear_.into();
        let position_: String = position_.to_string();

        sqlx::query_as!(
            DbAttachment,
            "SELECT a.* FROM attachments a
             INNER JOIN parts p ON p.id = a.part_id AND p.what = $1
             WHERE a.gear = $2
               AND a.position = $3
               AND a.attached <= $4
               AND a.detached > $4",
            what_,
            gear_,
            position_,
            time_
        )
        .fetch_optional(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(|a| a.map(Into::into))
    }

    /// Return Attachment if some other part is attached to same slot after the Event
    async fn attachment_find_successor(
        &mut self,
        part_id_: PartId,
        gear_: PartId,
        position_: Position,
        time_: OffsetDateTime,
        what: PartTypeId,
    ) -> TbResult<Option<Attachment>> {
        sqlx::query_as!(
            DbAttachment,
            "SELECT a.* FROM attachments a
             INNER JOIN parts p ON p.id = a.part_id AND p.what = $1
             WHERE a.gear = $2
               AND a.position = $3
               AND a.part_id <> $4
               AND a.attached > $5
             ORDER BY a.attached
             FOR UPDATE
             LIMIT 1",
            i32::from(what),
            i32::from(gear_),
            position_.to_string(),
            i32::from(part_id_),
            time_
        )
        .fetch_optional(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(|a| a.map(Into::into))
    }

    /// Return Attachment if self.part_id is attached somewhere after the event
    async fn attachment_find_later_attachment_for_part(
        &mut self,
        part_id_: PartId,
        time_: OffsetDateTime,
    ) -> TbResult<Option<Attachment>> {
        sqlx::query_as!(
            DbAttachment,
            "SELECT * FROM attachments
             WHERE part_id = $1
               AND attached > $2
             ORDER BY attached
             FOR UPDATE
             LIMIT 1",
            i32::from(part_id_),
            time_
        )
        .fetch_optional(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(|a| a.map(Into::into))
    }

    /// Iff self.part_id already attached just before self.time return that attachment
    async fn attachment_find_part_attached_already(
        &mut self,
        part_id_: PartId,
        gear_: PartId,
        position_: Position,
        time_: OffsetDateTime,
    ) -> TbResult<Option<Attachment>> {
        sqlx::query_as!(
            DbAttachment,
            "SELECT * FROM attachments
             WHERE part_id = $1
               AND gear = $2
               AND position = $3
               AND detached = $4
             FOR UPDATE",
            i32::from(part_id_),
            i32::from(gear_),
            position_.to_string(),
            time_
        )
        .fetch_optional(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(|a| a.map(Into::into))
    }

    async fn attachments_delete_by_parts(&mut self, list: &[tb_domain::Part]) -> TbResult<usize> {
        let list: Vec<i32> = list.iter().map(|s| i32::from(s.id)).collect();

        let result = sqlx::query!(
            "DELETE FROM attachments
             WHERE part_id = ANY($1)",
            &list as _
        )
        .execute(&mut **self.inner())
        .await
        .map_err(into_domain)?;

        Ok(result.rows_affected() as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn date() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1700000000).unwrap()
    }

    fn attachment() -> Attachment {
        Attachment {
            part_id: PartId::from(5),
            attached: date(),
            gear: PartId::from(1),
            position: tb_domain::Position::Front,
            detached: date(),
            usage: tb_domain::UsageId::from(
                Uuid::from_str("6ba7b810-9dad-11d1-80b4-00c04fd430c8").unwrap(),
            ),
        }
    }

    #[test]
    fn attachment_into_db_maps_ids() {
        let att = attachment();
        let db = DbAttachment::from(att);
        assert_eq!(db.part_id, 5);
        assert_eq!(db.gear, 1);
        assert_eq!(db.position, Some("front".to_string()));
        assert_eq!(db.usage, Uuid::from(att.usage));
    }

    #[test]
    fn attachment_db_roundtrip_preserves_fields() {
        let att = attachment();
        assert_eq!(Attachment::from(DbAttachment::from(att)), att);
    }

    #[test]
    fn attachment_db_is_clone() {
        let a = DbAttachment::from(attachment());
        let b = a.clone();
        assert_eq!(a, b);
        assert_eq!(a.part_id, 5);
    }

    #[test]
    fn attachment_null_position_maps_to_single() {
        // Legacy rows carry a NULL position; the domain maps it to single.
        let db = DbAttachment {
            position: None,
            ..DbAttachment::from(attachment())
        };
        let att = Attachment::from(db);
        assert_eq!(att.position, tb_domain::Position::Single);
    }
}

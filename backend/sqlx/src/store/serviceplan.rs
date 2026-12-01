use sqlx::FromRow;

use tb_domain::{PartId, ServicePlan, ServicePlanId, TbResult, UserId};
use uuid::Uuid;

use crate::{SqlxConn, into_domain, vec_into};

#[derive(Clone, Debug, PartialEq, FromRow)]
struct DbServicePlan {
    pub id: Uuid,
    pub part: Option<i32>,
    what: i32,
    hook: Option<i32>,
    position: Option<String>,
    name: String,
    pub days: Option<i32>,
    pub hours: Option<i32>,
    pub km: Option<i32>,
    pub climb: Option<i32>,
    pub descend: Option<i32>,
    pub rides: Option<i32>,
    pub uid: Option<i32>,
    pub energy: Option<i32>,
    /// The plan's accumulated snooze fractions: part id → fraction.
    pub snoozes: serde_json::Value,
}

impl From<ServicePlan> for DbServicePlan {
    fn from(value: ServicePlan) -> Self {
        let ServicePlan {
            id,
            part,
            what,
            hook,
            position,
            name,
            days,
            hours,
            km,
            climb,
            descend,
            rides,
            uid,
            energy,
            snoozes,
        } = value;
        Self {
            id: id.into(),
            part: part.map(Into::into),
            what: what.into(),
            hook: hook.map(Into::into),
            position: position.map(|p| p.to_string()),
            name,
            days,
            hours,
            km,
            climb,
            descend,
            rides,
            uid: uid.map(Into::into),
            energy,
            // The fractions are finite: the domain rejects non-finite input.
            snoozes: serde_json::to_value(snoozes).expect("snooze fractions are finite"),
        }
    }
}

impl From<DbServicePlan> for ServicePlan {
    fn from(value: DbServicePlan) -> Self {
        let DbServicePlan {
            id,
            part,
            what,
            hook,
            position,
            name,
            days,
            hours,
            km,
            climb,
            descend,
            rides,
            uid,
            energy,
            snoozes,
        } = value;
        Self {
            id: id.into(),
            part: part.map(Into::into),
            what: what.into(),
            hook: hook.map(Into::into),
            position: match position.as_deref() {
                Some("front") => Some(tb_domain::Position::Front),
                Some("rear") => Some(tb_domain::Position::Rear),
                _ => None,
            },
            name,
            days,
            hours,
            km,
            climb,
            descend,
            rides,
            uid: uid.map(Into::into),
            energy,
            // The store only writes valid snooze maps.
            snoozes: serde_json::from_value(snoozes).expect("valid snooze map"),
        }
    }
}

#[async_trait::async_trait]
impl<'c> tb_domain::ServicePlanStore for SqlxConn<'c> {
    async fn serviceplan_create(&mut self, plan: ServicePlan) -> TbResult<ServicePlan> {
        let plan = DbServicePlan::from(plan);
        sqlx::query_as!(
            DbServicePlan,
            "INSERT INTO service_plans (id, part, what, hook, position, name, days, hours, km, climb, descend, rides, uid, energy, snoozes)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
             RETURNING *",
            plan.id,
            plan.part,
            plan.what,
            plan.hook,
            plan.position,
            plan.name,
            plan.days,
            plan.hours,
            plan.km,
            plan.climb,
            plan.descend,
            plan.rides,
            plan.uid,
            plan.energy,
            plan.snoozes
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn serviceplan_get(&mut self, plan: ServicePlanId) -> TbResult<ServicePlan> {
        sqlx::query_as!(
            DbServicePlan,
            "SELECT * FROM service_plans WHERE id = $1",
            Uuid::from(plan)
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn serviceplan_update(&mut self, plan: ServicePlan) -> TbResult<ServicePlan> {
        let plan: DbServicePlan = plan.into();
        sqlx::query_as!(
            DbServicePlan,
            "UPDATE service_plans
             SET part = $2, what = $3, hook = $4, position = $5, name = $6, days = $7, hours = $8,
                 km = $9, climb = $10, descend = $11, rides = $12, uid = $13, energy = $14,
                 snoozes = $15
             WHERE id = $1
             RETURNING *",
            plan.id,
            plan.part,
            plan.what,
            plan.hook,
            plan.position,
            plan.name,
            plan.days,
            plan.hours,
            plan.km,
            plan.climb,
            plan.descend,
            plan.rides,
            plan.uid,
            plan.energy,
            plan.snoozes
        )
        .fetch_one(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(Into::into)
    }

    async fn serviceplan_delete(&mut self, plan: ServicePlanId) -> TbResult<usize> {
        let result = sqlx::query!("DELETE FROM service_plans WHERE id = $1", Uuid::from(plan))
            .execute(&mut **self.inner())
            .await
            .map_err(into_domain)?;

        Ok(result.rows_affected() as usize)
    }

    async fn by_part(&mut self, part_id: PartId) -> TbResult<Vec<ServicePlan>> {
        sqlx::query_as!(
            DbServicePlan,
            "SELECT * FROM service_plans WHERE part = $1",
            i32::from(part_id)
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(vec_into)
    }

    async fn by_user(&mut self, user_id: UserId) -> TbResult<Vec<ServicePlan>> {
        sqlx::query_as!(
            DbServicePlan,
            "SELECT * FROM service_plans WHERE uid = $1",
            i32::from(user_id)
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(vec_into)
    }

    async fn plans_snoozing(&mut self, part: PartId) -> TbResult<Vec<ServicePlan>> {
        // The snooze map is a flat jsonb object keyed by the part id's string
        // form; `?` is the jsonb key-existence operator.
        let key = i32::from(part).to_string();
        sqlx::query_as!(
            DbServicePlan,
            "SELECT * FROM service_plans WHERE snoozes ? $1",
            key
        )
        .fetch_all(&mut **self.inner())
        .await
        .map_err(into_domain)
        .map(vec_into)
    }

    async fn serviceplans_delete(&mut self, plans: &[ServicePlan]) -> TbResult<usize> {
        let plans: Vec<_> = plans.iter().map(|s| Uuid::from(s.id)).collect();

        let result = sqlx::query!("DELETE FROM service_plans WHERE id = ANY($1)", &plans as _)
            .execute(&mut **self.inner())
            .await
            .map_err(into_domain)?;

        Ok(result.rows_affected() as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::str::FromStr;
    use tb_domain::PartTypeId;

    fn uuid() -> Uuid {
        Uuid::from_str("6ba7b810-9dad-11d1-80b4-00c04fd430c8").unwrap()
    }

    fn serviceplan(
        part: Option<PartId>,
        hook: Option<PartTypeId>,
        uid: Option<UserId>,
    ) -> ServicePlan {
        ServicePlan {
            id: ServicePlanId::from(uuid()),
            part,
            what: PartTypeId::from(6),
            hook,
            position: None,
            name: "Lube chain".to_string(),
            days: Some(30),
            hours: Some(50),
            km: Some(1000),
            climb: Some(5000),
            descend: Some(5000),
            rides: Some(20),
            energy: Some(30000000),
            uid,
            snoozes: HashMap::new(),
        }
    }

    #[test]
    fn serviceplan_into_db_maps_options() {
        let plan = serviceplan(
            Some(PartId::from(3)),
            Some(PartTypeId::from(7)),
            Some(UserId::from(1)),
        );
        let db = DbServicePlan::from(plan.clone());
        assert_eq!(db.id, uuid::Uuid::from(plan.id));
        assert_eq!(db.part, Some(3));
        assert_eq!(db.hook, Some(7));
        assert_eq!(db.uid, Some(1));
        assert_eq!(db.snoozes, serde_json::json!({}));
        let db = DbServicePlan::from(serviceplan(None, None, None));
        assert_eq!(db.part, None);
        assert_eq!(db.hook, None);
        assert_eq!(db.uid, None);
    }

    #[test]
    fn serviceplan_into_db_maps_snoozes_to_part_ids() {
        let mut plan = serviceplan(Some(PartId::from(3)), None, None);
        plan.snoozes.insert(PartId::from(3), 1.5);
        let db = DbServicePlan::from(plan);
        assert_eq!(db.snoozes, serde_json::json!({ "3": 1.5 }));
    }

    #[test]
    fn serviceplan_db_roundtrip_preserves_fields() {
        let plan = serviceplan(
            Some(PartId::from(3)),
            Some(PartTypeId::from(7)),
            Some(UserId::from(1)),
        );
        assert_eq!(ServicePlan::from(DbServicePlan::from(plan.clone())), plan);
    }

    #[test]
    fn serviceplan_db_roundtrip_preserves_snoozes() {
        let mut plan = serviceplan(Some(PartId::from(3)), None, None);
        plan.snoozes.insert(PartId::from(3), 1.5);
        plan.snoozes.insert(PartId::from(4), 0.25);
        assert_eq!(ServicePlan::from(DbServicePlan::from(plan.clone())), plan);
    }
}

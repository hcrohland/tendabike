use std::collections::HashMap;

use crate::{
    Attachment, AttachmentStore, Error, IdKeyed, PartId, PartStore, PartTypeId, Position, Service,
    ServicePlanStore, ServiceStore, Session, ShopStore, Summary, TbResult, UserId,
};
#[cfg(test)]
use crate::{Part, ServiceId, Shop, ShopId, UsageId};
use derive_more::{Display, From, Into};
use serde_derive::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(
    Clone, Copy, Debug, Display, From, Into, Hash, PartialEq, Eq, Serialize, Deserialize, Default,
)]
pub struct ServicePlanId(Uuid);

impl ServicePlanId {
    pub(crate) fn new() -> Self {
        Uuid::now_v7().into()
    }

    async fn get(self, store: &mut impl ServicePlanStore) -> TbResult<ServicePlan> {
        store.serviceplan_get(self).await
    }

    pub(crate) async fn delete(
        self,
        user: &dyn Session,
        store: &mut (impl PartStore + ServicePlanStore + ServiceStore + ShopStore),
    ) -> TbResult<Vec<Service>> {
        let plan = self.get(store).await?;
        plan.checkuser(user, store).await?;

        let owner = match plan.part {
            Some(part) => part.read(store).await?.owner,
            None => plan.uid.unwrap_or(user.user_id()),
        };

        let res = Service::unlink_plan(self, owner, store).await?;

        // delete service plan
        ServicePlanStore::serviceplan_delete(store, self).await?;
        Ok(res)
    }

    /// Snoozes this plan for `part` by `fraction`: the fraction is added
    /// to the plan's accumulated snooze fraction for the part, so snoozes
    /// stack and the fraction is unbounded above. The (part, plan) pair must
    /// cohere — a specific plan is snoozed only by its own part, a generic
    /// plan by a part of its type, a gear-scoped generic plan only by a
    /// part of its type mounted on that gear at the plan's hook, and a
    /// positioned plan only by a part whose attachment at the plan's hook
    /// (on the plan's gear, when gear-scoped) carries the plan's position —
    /// an incoherent pair is rejected. Position-less plans keep the
    /// position-blind rules. The floor is 0; a fraction of 0 is a no-op
    /// (no write, an empty `Summary`). Snoozing records no work: no service
    /// is created or modified. Returns the `Summary` carrying the updated
    /// plan.
    pub(crate) async fn snooze(
        self,
        part: PartId,
        fraction: f64,
        user: &dyn Session,
        store: &mut (impl PartStore + ServicePlanStore + ShopStore + AttachmentStore),
    ) -> TbResult<Summary> {
        // Non-finite fractions (NaN, ±inf) are rejected as well: the
        // store cannot serialize them.
        if !fraction.is_finite() || fraction < 0.0 {
            return Err(Error::BadRequest(format!(
                "snooze fraction must be a finite non-negative number, got {fraction}"
            )));
        }
        let mut plan = self.get(store).await?;
        plan.checkuser(user, store).await?;
        // The (part, plan) pair must cohere: a specific plan (no hook) is
        // snoozed only by its own part; a generic plan (for a hook) by a part
        // of its type — and, when scoped to a gear, a part mounted on that
        // gear at the hook. A positioned plan adds the position: the part's
        // attachment at the hook must carry the plan's position. An
        // incoherent pair would store an inert entry the plan never applies.
        let coherent = match plan.hook {
            None => plan.part.is_some_and(|plan_part| plan_part == part),
            Some(hook) => {
                let p = part.read(store).await?;
                if p.what != plan.what {
                    false
                } else if let Some(position) = plan.position {
                    Attachment::attached_at_position(
                        part,
                        plan.part,
                        hook,
                        position,
                        OffsetDateTime::now_utc(),
                        store,
                    )
                    .await?
                } else if let Some(gear) = plan.part {
                    Attachment::attached_at(part, gear, hook, OffsetDateTime::now_utc(), store)
                        .await?
                } else {
                    true
                }
            }
        };
        if !coherent {
            return Err(Error::BadRequest(format!(
                "part {} does not cohere with plan {}",
                i32::from(part),
                plan.id
            )));
        }
        if fraction == 0.0 {
            return Ok(Summary::default());
        }
        let accumulated = plan.snoozes.get(&part).copied().unwrap_or(0.0) + fraction;
        plan.snoozes.insert(part, accumulated);
        let plan = store.serviceplan_update(plan).await?;
        let mut summary = Summary::default();
        summary.plans.upsert(plan);
        Ok(summary)
    }

    /// Clears this plan's accumulated snooze for `part`: a real service ends
    /// the postponement, so the part's due-ness returns to the plain limit
    /// minus usage. Returns the updated plan, or `None` when there was no
    /// accumulated snooze for the part (no write, mirroring the snooze op's
    /// no-op rule). Snoozes stay a way to postpone due-ness without work:
    /// only a real service (or a plan-limit edit) ends them.
    pub(crate) async fn clear_snooze(
        self,
        part: PartId,
        store: &mut impl ServicePlanStore,
    ) -> TbResult<Option<ServicePlan>> {
        let mut plan = self.get(store).await?;
        if plan.snoozes.remove(&part).is_some() {
            Ok(Some(store.serviceplan_update(plan).await?))
        } else {
            Ok(None)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServicePlan {
    #[serde(default = "ServicePlanId::new")]
    pub id: ServicePlanId,
    /// the gear or part involved
    /// if hook is None the plan is for a specific part
    /// if it's Some(hook) it is a generic plan for that hook
    pub part: Option<PartId>,
    /// This is only really used for generic plans
    /// for a specific part it is set to the PartType of the part
    pub what: PartTypeId,
    /// where it is attached
    pub hook: Option<PartTypeId>,
    /// The position this plan targets: refines the hook for positioned types.
    /// A plan with a position targets only that position of the part type;
    /// a plan with no position covers the whole type.
    #[serde(default)]
    pub position: Option<Position>,
    pub name: String,
    /// Time until service
    pub days: Option<i32>,
    /// Usage time
    pub hours: Option<i32>,
    /// Usage distance
    pub km: Option<i32>,
    /// Overall climbing
    pub climb: Option<i32>,
    /// Overall descending
    pub descend: Option<i32>,
    /// number of activities
    pub rides: Option<i32>,
    /// User for generic plans
    pub uid: Option<UserId>,
    /// Energy expended
    #[serde(rename = "kJ")]
    pub energy: Option<i32>,
    /// The accumulated snooze fraction per part: snoozing a (part, plan)
    /// adds the snoozed fraction to that part's entry, extending the plan's
    /// effective limits for it. The plan owns the state; a part holds none
    /// of it. Any edit of the plan resets this map to empty.
    #[serde(default)]
    pub snoozes: HashMap<PartId, f64>,
}

impl IdKeyed for ServicePlan {
    type Key = ServicePlanId;
    fn key(&self) -> Self::Key {
        self.id
    }
}

impl ServicePlan {
    /// Deletes a specific set of service plans. The user-deletion cascade
    /// (ADR-0012) uses this: the caller already owns these plans.
    pub(crate) async fn delete_many(
        plans: &[ServicePlan],
        store: &mut impl ServicePlanStore,
    ) -> TbResult<usize> {
        store.serviceplans_delete(plans).await
    }

    async fn checkuser(
        &self,
        user: &dyn Session,
        store: &mut (impl PartStore + ShopStore),
    ) -> TbResult<()> {
        if let Some(part) = self.part {
            part.checkuser(user, store).await?;
        } else if self.uid != Some(user.user_id()) {
            return Err(crate::Error::BadRequest(format!(
                "user mismatch {} != {:?}",
                user.user_id(),
                self.uid
            )));
        }
        Ok(())
    }

    pub(crate) async fn create(
        mut self,
        user: &dyn Session,
        store: &mut (impl PartStore + ServicePlanStore),
    ) -> TbResult<Self> {
        // Validate the position against the type's declared positions: a
        // positioned type must carry one of its declared positions (or none,
        // to cover the whole type); a non-positioned type must carry none.
        if let Some(pos) = self.position {
            let parttype = self.what.get()?;
            if !parttype.positions.contains(&pos) {
                return Err(Error::BadRequest(format!(
                    "position {pos} is not valid for type {}",
                    parttype.name
                )));
            }
        }
        self.id = ServicePlanId::new();
        self.uid = match self.part {
            Some(_) => None,
            None => Some(user.user_id()),
        };
        // snoozes are server state: a fresh plan has none, whatever the
        // client sent.
        self.snoozes = HashMap::new();
        store.serviceplan_create(self).await
    }

    pub(crate) async fn update(
        mut self,
        user: &dyn Session,
        store: &mut (impl PartStore + ServicePlanStore + ShopStore),
    ) -> TbResult<ServicePlan> {
        let plan = self.id.get(store).await?;
        plan.checkuser(user, store).await?;
        // You cannot change these
        self.part = plan.part;
        self.what = plan.what;
        self.hook = plan.hook;
        self.position = plan.position;
        self.uid = plan.uid;
        // any edit of the plan resets all of its snoozes
        self.snoozes = HashMap::new();
        store.serviceplan_update(self).await
    }

    pub(crate) async fn for_part(
        part: PartId,
        store: &mut impl ServicePlanStore,
    ) -> TbResult<Vec<Self>> {
        store.by_part(part).await
    }

    pub(crate) async fn for_user(
        uid: &UserId,
        store: &mut impl ServicePlanStore,
    ) -> TbResult<Vec<Self>> {
        store.by_user(*uid).await
    }

    /// Removes `part`'s entry from the snooze map of every plan that carries
    /// it: the part-deletion cascade. A part with a specific plan cannot be
    /// deleted while the plan is active, so only generic plans carry an entry.
    /// Returns the updated plans (none when no plan carried an entry — no
    /// writes).
    pub(crate) async fn clear_snoozes_for_part(
        part: PartId,
        store: &mut impl ServicePlanStore,
    ) -> TbResult<Vec<Self>> {
        let mut updated = Vec::new();
        for mut plan in store.plans_snoozing(part).await? {
            plan.snoozes.remove(&part);
            updated.push(store.serviceplan_update(plan).await?);
        }
        Ok(updated)
    }
}

#[cfg(test)]
mod serviceplan_tests;

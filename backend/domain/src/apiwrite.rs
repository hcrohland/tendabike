/*
   tendabike - the bike maintenance tracker

   Copyright (C) 2023  Christoph Rohland

   This program is free software: you can redistribute it and/or modify
   it under the terms of the GNU Affero General Public License as published
   by the Free Software Foundation, either version 3 of the License, or
   (at your option) any later version.

   This program is distributed in the hope that it will be useful,
   but WITHOUT ANY WARRANTY; without even the implied warranty of
   MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
   GNU Affero General Public License for more details.

   You should have received a copy of the GNU Affero General Public License
   along with this program.  If not, see <https://www.gnu.org/licenses/>.

*/

//! The `ApiWrite` dispatch (ADR-0005, executable spec #446 §3).
//!
//! `ApiWrite` is the one in-memory message an API write becomes on its way
//! through the per-user loop: a flat enum with one variant per mutating
//! route, entity-prefixed, each variant carrying exactly the operation's
//! parsed arguments — the same values the current axum handlers extract.
//! Reads are not `ApiWrite` variants; they bypass the loop.
//!
//! No variant carries a `user_id`: the channel is per-user, the loop runs in
//! that user's context, and the `Session` the caller supplies carries the
//! identity.
//!
//! [`read`] applies one `ApiWrite` through the domain layer — the same call
//! the current axum handler makes, minus the HTTP extraction and minus
//! `begin`/`commit`: the loop drives the transaction, and this runs inside
//! one live connection. It is bounded by the `Store` marker, not by the
//! caller's `Txn` trait, so it stays verifiable on the `MockStore` double
//! and on `SqlxConn` per the store-seam contract, with the Postgres
//! behavior as the source of truth.
//!
//! The return is the `Summary` of everything the operation touched, per the
//! write contract in `docs/agents/domain-flow.md`, wrapped in a
//! [`WriteOutcome`]:
//!
//! - operations that already return a `Summary` pass it through;
//! - bare-entity operations are wrapped into a one-entry `Summary` (`+=`);
//! - deletes report their entity as a `None` tombstone: every non-create
//!   mutation returns 204 and the stream frame is the sole delivery of the
//!   change (spec #446 §6.2), so a deleted entity must reach the client as
//!   a tombstone — the stream merge drops it;
//! - a `ShopSubscription` and a `User` are not kinds of the `Summary`, so
//!   subscription writes and onboarding writes report an empty `Summary` —
//!   the stream carries nothing for them, and the HTTP response is their
//!   delivery;
//! - the one write whose result is an operation outcome the `Summary`
//!   cannot carry is `ActivityDescend`: the CSV rows the domain matched and
//!   skipped (the [`DescendReport`]) ride the HTTP response body — the
//!   matched activities' state still rides the frame (the §6.2 deviation).

use crate::{
    Activity, ActivityId, DescendReport, Error, Notification, NotificationId, OnboardingStatus,
    Part, PartId, PartNote, PartNoteId, PartTypeId, Position, Service, ServiceId, ServicePlan,
    ServicePlanId, Session, Shop, ShopId, Store, SubscriptionId, Summary, TbResult,
    attach_assembly, detach_assembly, dispose_assembly, recover_assembly,
};
use serde_derive::{Deserialize, Serialize};
use time::OffsetDateTime;

/// The parsed multipart file of a file-note upload — the raw fields as the
/// handler's parser extracts them, before any fallback. Fallbacks for
/// blank/missing `name` and `filename` are applied by the domain op: both the
/// create and update routes resolve them the same way.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteFile {
    /// The note's display name; blank or missing.
    pub name: Option<String>,
    /// The file's MIME type.
    pub mime: String,
    /// The uploaded file's name; blank or missing.
    pub filename: Option<String>,
    /// The file's bytes.
    pub data: Vec<u8>,
}

/// One mutating API route, as the per-user loop receives it.
///
/// The variants are the full mutating route table of `backend/axum`
/// (`src/domain/*.rs` plus the two onboarding routes),
/// entity-prefixed. The admin routes are deliberately absent: they are
/// admin-triggered, not user writes (spec #446 §3).
#[derive(Clone, Debug, PartialEq)]
pub enum ApiWrite {
    // --- activity (`/api/activ`) ---
    /// `PUT /api/activ/{id}` — change an activity. The path id and the
    /// body's id must agree; that check is the presentation's (the domain op
    /// has no path-id concept).
    ActivityUpdate { activity: Activity },
    /// `DELETE /api/activ/{id}`.
    ActivityDelete { id: ActivityId },
    /// `POST /api/activ/descend` — the raw CSV body; the domain matches the
    /// rows against the user's activities by time.
    ActivityDescend { data: String },
    /// `POST /api/activ/defaultgear` — make this gear the default for the
    /// activity types it serves.
    ActivityDefaultGear { gear: PartId },

    // --- attachment (`/api/part`) ---
    /// `POST /api/part/attach`
    AttachmentAttach {
        part: PartId,
        time: OffsetDateTime,
        gear: PartId,
        hook: PartTypeId,
        /// The position for positioned types (one of the type's declared
        /// positions); absent for every other type.
        position: Option<Position>,
        all: bool,
    },
    /// `POST /api/part/detach`
    AttachmentDetach {
        part: PartId,
        time: OffsetDateTime,
        all: bool,
    },
    /// `POST /api/part/dispose`
    AttachmentDispose {
        part: PartId,
        time: OffsetDateTime,
        all: bool,
    },
    /// `POST /api/part/recover`
    AttachmentRecover { part: PartId, all: bool },

    // --- part (`/api/part`) ---
    /// `POST /api/part`
    PartCreate {
        name: String,
        vendor: String,
        model: String,
        what: PartTypeId,
        purchase: OffsetDateTime,
    },
    /// `PUT /api/part/{part}`
    PartChange {
        id: PartId,
        name: String,
        vendor: String,
        model: String,
        purchase: OffsetDateTime,
    },
    /// `DELETE /api/part/{part}`
    PartDelete { id: PartId },

    // --- partnote (`/api/part`) ---
    /// `POST /api/part/{part}/notes`
    PartNoteCreateText { part: PartId, name: String },
    /// `POST /api/part/{part}/notes/file` — the parsed multipart file; the
    /// domain op applies its own `name`/`filename` fallbacks.
    PartNoteCreateFile { part: PartId, file: NoteFile },
    /// `PUT /api/part/notes/{id}`
    PartNoteUpdateText { id: PartNoteId, name: String },
    /// `PUT /api/part/notes/{id}/file` — the parsed multipart file; the
    /// domain op applies its own fallbacks to the stored note.
    PartNoteUpdateFile { id: PartNoteId, file: NoteFile },
    /// `DELETE /api/part/notes/{id}/file`
    PartNoteRemoveFile { id: PartNoteId },
    /// `DELETE /api/part/notes/{id}`
    PartNoteDelete { id: PartNoteId },

    // --- service (`/api/service`) ---
    /// `POST /api/service`
    ServiceCreate {
        part: PartId,
        time: OffsetDateTime,
        name: String,
        notes: String,
        plans: Vec<ServicePlanId>,
    },
    /// `PUT /api/service`
    ServiceUpdate { service: Service },
    /// `DELETE /api/service/{id}`
    ServiceDelete { id: ServiceId },
    /// `POST /api/service/redo`
    ServiceRedo { service: Service },

    // --- serviceplan (`/api/plan`) ---
    /// `POST /api/plan`
    ServicePlanCreate { plan: ServicePlan },
    /// `PUT /api/plan`
    ServicePlanUpdate { plan: ServicePlan },
    /// `DELETE /api/plan/{id}`
    ServicePlanDelete { id: ServicePlanId },
    /// `POST /api/plan/{id}/snooze` — snooze the plan for `part` by
    /// `fraction`.
    ServicePlanSnooze {
        id: ServicePlanId,
        part: PartId,
        fraction: f64,
    },

    // --- shop (`/api/shop`) ---
    /// `POST /api/shop`
    ShopCreate {
        name: String,
        description: Option<String>,
        auto_approve: bool,
    },
    /// `PUT /api/shop/{shop}`
    ShopUpdate {
        id: ShopId,
        name: String,
        description: Option<String>,
        auto_approve: bool,
    },
    /// `DELETE /api/shop/{shop}`
    ShopDelete { id: ShopId },
    /// `POST /api/shop/{shop}/parts`
    ShopRegisterPart { shop: ShopId, part: PartId },
    /// `DELETE /api/shop/{shop}/parts/{part}`
    ShopUnregisterPart { shop: ShopId, part: PartId },
    /// `POST /api/shop/subscriptions`
    ShopSubscriptionCreate {
        shop: ShopId,
        message: Option<String>,
    },
    /// `POST /api/shop/subscriptions/{subscription}/approve`
    ShopSubscriptionApprove {
        id: SubscriptionId,
        message: Option<String>,
    },
    /// `POST /api/shop/subscriptions/{subscription}/reject`
    ShopSubscriptionReject {
        id: SubscriptionId,
        message: Option<String>,
    },
    /// `DELETE /api/shop/subscriptions/{subscription}`
    ShopSubscriptionCancel { id: SubscriptionId },

    // --- notification (`/api/notification`) ---
    /// `POST /api/notification/{id}/read` — read a single notification
    /// (lifecycle-aware: persistent → mark seen, transient → delete).
    NotificationRead { id: NotificationId },
    /// `POST /api/notification/read-all` — read all of the user's
    /// notifications (lifecycle-aware for each).
    NotificationReadAll,
    /// `DELETE /api/notification/{id}` — delete a notification (any of the
    /// recipient's; the recipient guard applies).
    NotificationDelete { id: NotificationId },

    // --- user (onboarding) ---
    /// Import the user's gear from the provider (the onboarding's first
    /// step, spec #829): the gear import only, no activity sync. The
    /// dialog presents the discovered gear, and the user then decides on
    /// the activity sync. The gear import is the provider's work (the
    /// loop's `import_gear`); the domain part is a status guard only.
    UserOnboardingGear,
    /// Queue the activity sync (the onboarding's second step, spec #829):
    /// the activity sync only, no gear import. The query's `time`,
    /// 0 = "now". The activity sync is the provider's work (the loop's
    /// `queue_sync`); the domain part is the status guard plus the
    /// completion update.
    UserOnboardingSync { time: i64 },
    /// Postpone the initial sync (no route arguments).
    UserOnboardingPostpone,
}

/// A gear item discovered by the onboarding gear import (spec #829): the
/// name and the part type (the category — a bike, a shoe). The onboarding
/// sync's response body lists them so the dialog can present the gear; the
/// parts themselves ride the write's `Summary` frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GearItem {
    /// The gear's display name.
    pub name: String,
    /// The gear's part type (the category: a bike, a shoe).
    pub what: PartTypeId,
}

/// The outcome of one applied [`ApiWrite`]: the `Summary` of everything the
/// operation touched (the SSE frame the caller pushes to the user's
/// streams), plus — for the writes whose result is an operation outcome the
/// `Summary` cannot carry — that outcome.
///
/// Today that is [`ApiWrite::ActivityDescend`] (the CSV rows the domain
/// matched and skipped, the [`DescendReport`]) and [`ApiWrite::UserOnboardingGear`]
/// (the discovered gear items, the [`GearItem`]s the onboarding dialog
/// presents). The matched/created state still rides the frame (the spec
/// #446 §6.2 deviation).
#[derive(Clone, Debug, PartialEq)]
pub enum WriteOutcome {
    /// The write's `Summary` (every write except the descend and the
    /// onboarding gear import).
    Summary(Summary),
    /// `ActivityDescend`: the `Summary` plus the match report of the CSV
    /// rows.
    Descend {
        summary: Summary,
        report: DescendReport,
    },
    /// `UserOnboardingGear`: the `Summary` (the created gear parts) plus the
    /// list of discovered gear items (the onboarding dialog's response body).
    /// The gear parts themselves ride the `Summary` frame; the `gear` items
    /// are the response body the dialog presents.
    OnboardingGear {
        summary: Summary,
        gear: Vec<GearItem>,
    },
}

impl WriteOutcome {
    /// The `Summary` of everything the write touched — the frame the
    /// caller pushes to the user's streams.
    pub fn summary(&self) -> &Summary {
        match self {
            Self::Summary(summary) => summary,
            Self::Descend { summary, .. } => summary,
            Self::OnboardingGear { summary, .. } => summary,
        }
    }
}

/// Apply one [`ApiWrite`] through the domain layer.
///
/// This is the single entry point the loop and the write handlers use to
/// apply an API write. It runs **inside** one live transaction — the loop
/// owns `begin`/`commit`/`rollback` — so it takes the session and the store
/// by mutable reference, exactly like the domain operations it calls, and it
/// never touches the transaction lifecycle itself.
///
/// Each arm is the same call the current axum handler makes, minus the HTTP
/// extraction: path ids are already in their domain types, and the
/// non-parameterized constants the handlers pass (`None` service successor,
/// the `PartNote` created-time, a part's `None` source) are replicated here.
///
/// The `UserOnboarding*` arms do the **domain part only** — the status guard
/// (the same `BadRequest` messages as the webhook handlers) and, for the sync
/// step, the status update. The provider-side work (the gear import, the
/// queued activity sync) is deliberately not part of this crate: the domain
/// cannot depend on a provider driver (the dependency direction is
/// `domain ← provider`), and the domain's store bound is `Store`, not a
/// provider store. The loop runs the provider side — `import_gear` for
/// `UserOnboardingGear`, `queue_sync` for `UserOnboardingSync` — in the same
/// transaction.
///
/// Returns the `Summary` of everything the operation touched (see the module
/// docs for how bare-entity results, tombstones, and the non-Summary
/// `ShopSubscription`/`User` outcomes are reported), wrapped in a
/// [`WriteOutcome`] (the descend carries its [`DescendReport`] alongside).
pub async fn exec(
    write: ApiWrite,
    session: &dyn Session,
    store: &mut impl Store,
) -> TbResult<WriteOutcome> {
    match write {
        // --- activity ---
        ApiWrite::ActivityUpdate { activity } => Ok(WriteOutcome::Summary(
            activity.update(session, store).await?,
        )),
        ApiWrite::ActivityDelete { id } => {
            Ok(WriteOutcome::Summary(id.delete(session, store).await?))
        }
        ApiWrite::ActivityDescend { data } => {
            // The op also reports the rows it matched and skipped (the
            // handler's response body): the Summary is what the stream
            // frame carries, the report what the response carries.
            let (summary, report) = Activity::csv2descend(data.as_bytes(), session, store).await?;
            Ok(WriteOutcome::Descend { summary, report })
        }
        ApiWrite::ActivityDefaultGear { gear } => Ok(WriteOutcome::Summary(
            Activity::set_default_part(gear, session, store).await?,
        )),

        // --- attachment ---
        ApiWrite::AttachmentAttach {
            part,
            time,
            gear,
            hook,
            position,
            all,
        } => Ok(WriteOutcome::Summary(
            attach_assembly(session, part, time, gear, hook, position, all, store).await?,
        )),
        ApiWrite::AttachmentDetach { part, time, all } => Ok(WriteOutcome::Summary(
            detach_assembly(session, part, time, all, store).await?,
        )),
        ApiWrite::AttachmentDispose { part, time, all } => Ok(WriteOutcome::Summary(
            dispose_assembly(session, part, time, all, store).await?,
        )),
        ApiWrite::AttachmentRecover { part, all } => Ok(WriteOutcome::Summary(
            recover_assembly(session, part, all, store).await?,
        )),

        // --- part ---
        ApiWrite::PartCreate {
            name,
            vendor,
            model,
            what,
            purchase,
        } => {
            // `source` is a provider import detail the route does not
            // parameterize: a part created through the API has none.
            let part =
                Part::create(name, vendor, model, what, None, purchase, session, store).await?;
            Ok(WriteOutcome::Summary(one_part(part)))
        }
        ApiWrite::PartChange {
            id,
            name,
            vendor,
            model,
            purchase,
        } => {
            let part = id
                .change(name, vendor, model, purchase, session, store)
                .await?;
            Ok(WriteOutcome::Summary(one_part(part)))
        }
        ApiWrite::PartDelete { id } => {
            // The op returns the Summary of everything it touched: the part's
            // tombstone (the stream merge drops it) plus any generic plan it
            // snoozed on, cleaned up.
            Ok(WriteOutcome::Summary(id.delete(session, store).await?))
        }

        // --- partnote ---
        ApiWrite::PartNoteCreateText { part, name } => {
            let note = part
                .note_create_text(session, name, OffsetDateTime::now_utc(), store)
                .await?;
            Ok(WriteOutcome::Summary(one_part_note(note)))
        }
        ApiWrite::PartNoteCreateFile { part, file } => {
            let note = part
                .note_create_file(
                    session,
                    file.name,
                    file.mime,
                    file.filename,
                    file.data.len() as i64,
                    file.data,
                    OffsetDateTime::now_utc(),
                    store,
                )
                .await?;
            Ok(WriteOutcome::Summary(one_part_note(note)))
        }
        ApiWrite::PartNoteUpdateText { id, name } => {
            let note = id.update_text(session, name, store).await?;
            Ok(WriteOutcome::Summary(one_part_note(note)))
        }
        ApiWrite::PartNoteUpdateFile { id, file } => {
            let note = id
                .update_file(
                    session,
                    file.name,
                    file.mime,
                    file.filename,
                    file.data.len() as i64,
                    file.data,
                    store,
                )
                .await?;
            Ok(WriteOutcome::Summary(one_part_note(note)))
        }
        ApiWrite::PartNoteRemoveFile { id } => {
            let note = id.remove_file(session, store).await?;
            Ok(WriteOutcome::Summary(one_part_note(note)))
        }
        ApiWrite::PartNoteDelete { id } => {
            // The op returns the id; report the note as a tombstone.
            id.delete(session, store).await?;
            let mut summary = Summary::default();
            summary.part_notes.tombstone(id);
            Ok(WriteOutcome::Summary(summary))
        }

        // --- service ---
        ApiWrite::ServiceCreate {
            part,
            time,
            name,
            notes,
            plans,
        } => {
            // `successor` is a redo of an existing service; the create route
            // always starts a new chain.
            Ok(WriteOutcome::Summary(
                Service::create(part, time, name, notes, None, plans, session, store).await?,
            ))
        }
        ApiWrite::ServiceUpdate { service } => {
            Ok(WriteOutcome::Summary(service.update(session, store).await?))
        }
        ApiWrite::ServiceDelete { id } => {
            Ok(WriteOutcome::Summary(id.delete(session, store).await?))
        }
        ApiWrite::ServiceRedo { service } => {
            Ok(WriteOutcome::Summary(service.redo(session, store).await?))
        }

        // --- serviceplan ---
        ApiWrite::ServicePlanCreate { plan } => {
            let plan = plan.create(session, store).await?;
            Ok(WriteOutcome::Summary(one_service_plan(plan)))
        }
        ApiWrite::ServicePlanUpdate { plan } => {
            let plan = plan.update(session, store).await?;
            Ok(WriteOutcome::Summary(one_service_plan(plan)))
        }
        ApiWrite::ServicePlanDelete { id } => {
            // The op reports the services it unlinked; the plan itself is
            // deleted as well, so report it as a tombstone too.
            let services = id.delete(session, store).await?;
            let mut summary = Summary::default();
            summary.services.upsert_all(services);
            summary.plans.tombstone(id);
            Ok(WriteOutcome::Summary(summary))
        }
        ApiWrite::ServicePlanSnooze { id, part, fraction } => Ok(WriteOutcome::Summary(
            id.snooze(part, fraction, session, store).await?,
        )),

        // --- shop ---
        ApiWrite::ShopCreate {
            name,
            description,
            auto_approve,
        } => {
            let shop =
                ShopId::create(name, description, auto_approve, session.user_id(), store).await?;
            Ok(WriteOutcome::Summary(one_shop(shop)))
        }
        ApiWrite::ShopUpdate {
            id,
            name,
            description,
            auto_approve,
        } => {
            let id = ShopId::get(id.into(), session.user_id(), store).await?;
            let shop = id
                .update(name, description, auto_approve, session.user_id(), store)
                .await?;
            Ok(WriteOutcome::Summary(one_shop(shop)))
        }
        ApiWrite::ShopDelete { id } => {
            let id = ShopId::get(id.into(), session.user_id(), store).await?;
            id.delete(session.user_id(), store).await?;
            let mut summary = Summary::default();
            summary.shops.tombstone(id);
            Ok(WriteOutcome::Summary(summary))
        }
        ApiWrite::ShopRegisterPart { shop, part } => Ok(WriteOutcome::Summary(
            shop.register_part(part, session, store).await?,
        )),
        ApiWrite::ShopUnregisterPart { shop, part } => Ok(WriteOutcome::Summary(
            shop.unregister_part(part, session, store).await?,
        )),

        // A `ShopSubscription` is not a kind of the `Summary`, so the
        // subscription itself is not in the summary. The notifications it
        // creates (side effects) ride the summary.
        ApiWrite::ShopSubscriptionCreate { shop, message } => Ok(WriteOutcome::Summary(
            shop.subscribe(message, session.user_id(), store).await?,
        )),
        ApiWrite::ShopSubscriptionApprove { id, message } => {
            let sub_id = SubscriptionId::get(id.into(), session.user_id(), store).await?;
            let shop_id = sub_id.read(session.user_id(), store).await?.shop_id;
            Ok(WriteOutcome::Summary(
                shop_id
                    .approve_subscription(sub_id, message, session.user_id(), store)
                    .await?,
            ))
        }
        ApiWrite::ShopSubscriptionReject { id, message } => {
            let sub_id = SubscriptionId::get(id.into(), session.user_id(), store).await?;
            let shop_id = sub_id.read(session.user_id(), store).await?.shop_id;
            Ok(WriteOutcome::Summary(
                shop_id
                    .reject_subscription(sub_id, message, session.user_id(), store)
                    .await?,
            ))
        }
        ApiWrite::ShopSubscriptionCancel { id } => {
            let sub_id = SubscriptionId::get(id.into(), session.user_id(), store).await?;
            let shop_id = sub_id.read(session.user_id(), store).await?.shop_id;
            Ok(WriteOutcome::Summary(
                shop_id
                    .cancel_subscription(sub_id, session.user_id(), store)
                    .await?,
            ))
        }

        // --- notification ---
        ApiWrite::NotificationRead { id } => Ok(WriteOutcome::Summary(
            id.read(session.user_id(), store).await?,
        )),
        ApiWrite::NotificationReadAll => Ok(WriteOutcome::Summary(
            Notification::read_all(session.user_id(), store).await?,
        )),
        ApiWrite::NotificationDelete { id } => Ok(WriteOutcome::Summary(
            id.delete(session.user_id(), store).await?,
        )),

        // --- user (onboarding) ---

        // The gear import step (spec #829): the domain part is a status guard
        // only — the gear import is the provider's work (the loop's
        // `import_gear`), not the domain's. A `User` is not in any `Summary`,
        // so the result is empty.
        ApiWrite::UserOnboardingGear => {
            // The lightweight single-row read: the guard needs only the
            // onboarding status, not the `UserState` composite (this is a
            // write path — spec #558 §3.5's composite is for the per-user
            // routes only).
            let user = session.user_id().record(store).await?;
            if user.onboarding_status != OnboardingStatus::Pending {
                return Err(Error::BadRequest(
                    "Onboarding already completed or postponed".to_string(),
                ));
            }
            Ok(WriteOutcome::Summary(Summary::default()))
        }
        // The activity sync step (spec #829): the domain part is the status
        // guard plus the completion update — the activity sync is the
        // provider's work (the loop's `queue_sync`), not the domain's.
        ApiWrite::UserOnboardingSync { .. } => {
            // The lightweight single-row read: the guard needs only the
            // onboarding status, not the `UserState` composite (this is a
            // write path — spec #558 §3.5's composite is for the per-user
            // routes only).
            let user = session.user_id().record(store).await?;
            if user.onboarding_status.is_initial_sync_completed() {
                return Err(Error::BadRequest(
                    "Initial sync already triggered".to_string(),
                ));
            }
            session
                .user_id()
                .set_onboarding_status(OnboardingStatus::Completed, store)
                .await?;
            Ok(WriteOutcome::Summary(Summary::default()))
        }
        ApiWrite::UserOnboardingPostpone => {
            let user = session.user_id().record(store).await?;
            if user.onboarding_status != OnboardingStatus::Pending {
                return Err(Error::BadRequest(
                    "Initial sync already completed or postponed".to_string(),
                ));
            }
            session
                .user_id()
                .set_onboarding_status(OnboardingStatus::InitialSyncPostponed, store)
                .await?;
            Ok(WriteOutcome::Summary(Summary::default()))
        }
    }
}

/// A one-entry [`Summary`] upserting a single entity — the body of the three-line
/// shape (`Summary::default()` + `upsert` + `Ok`) that every bare-entity arm repeats.
/// One helper per entity kind: each names the [`Summary`] field the entity upserts into.
macro_rules! one_entry_summary {
    ($name:ident, $field:ident, $entity:ty) => {
        fn $name(entity: $entity) -> Summary {
            let mut summary = Summary::default();
            summary.$field.upsert(entity);
            summary
        }
    };
}

one_entry_summary!(one_part, parts, Part);
one_entry_summary!(one_part_note, part_notes, PartNote);
one_entry_summary!(one_service_plan, plans, ServicePlan);
one_entry_summary!(one_shop, shops, Shop);

#[cfg(test)]
mod apiwrite_tests;

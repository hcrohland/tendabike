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

//! Activity handling for the TendaBike backend
//!
//! struct Activity captures all data of an athlete's activity
//!
//! By assigning a gear to the activity it gets accounted with that gear and all it's parts attached
//! at the start time of the activity
//! Most operations are done on the ActivityId though
//!

use anyhow::Context;
use derive_more::{Display, From, Into};
use log::{debug, info, trace, warn};
use serde_derive::{Deserialize, Serialize};
use time::{OffsetDateTime, PrimitiveDateTime, macros::format_description};

use crate::{
    ActTypeId, ActivityStore, Attachment, AttachmentStore, Error, IdKeyed, PartId, PartStore,
    ServiceStore, Session, ShopStore, Summary, TbResult, Usage, UsageId, UsageStore, UserId,
};
#[cfg(test)]
use crate::{IdKeyedMap, MAX_TIME, Part, PartTypeId, round_time};

/// The Id of an Activity
///
/// Most operations for activities are done on the Id alone
///
/// An opaque identifier. The domain treats it as an opaque string and never
/// interprets its contents; its string form is owned by the provider that
/// created it.
#[derive(
    Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, From, Into, Display,
)]
pub struct ActivityId(String);

impl From<&str> for ActivityId {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

/// Round a UTC offset, in whole seconds, to the nearest 30 minutes.
///
/// Integer division truncates toward zero, so negative offsets round toward
/// zero as well: `+5:45` becomes `+6:00`, `-5:45` becomes `-5:30`, and
/// offsets already on a 30-minute boundary come back unchanged. This is the
/// one rule both store adapters apply on every read, so domain code can
/// rely on returned activities carrying a 30-minute-granularity offset.
pub fn round_offset(whole_seconds: i32) -> i32 {
    (whole_seconds + 900) / 1800 * 1800
}

/// The updatable values of an activity that a value import can commit: every
/// field is optional, and a field the row does not carry is left as the stored
/// activity has it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct ActivityValues {
    /// Total climbing
    pub climb: Option<i32>,
    /// Total descending
    pub descend: Option<i32>,
    /// Covered distance
    pub distance: Option<i32>,
    /// Activity time
    pub time: Option<i32>,
    /// Duration
    pub duration: Option<i32>,
    /// Average energy output
    pub energy: Option<i32>,
}

impl ActivityValues {
    /// The activity with these values applied on top: every field the row
    /// carries replaces the stored one, every field it does not carries keeps
    /// the stored value.
    fn apply_to(&self, act: &Activity) -> Activity {
        Activity {
            climb: self.climb.or(act.climb),
            descend: self.descend.or(act.descend),
            distance: self.distance.or(act.distance),
            time: self.time.or(act.time),
            duration: self.duration.unwrap_or(act.duration),
            energy: self.energy.or(act.energy),
            ..act.clone()
        }
    }
}

/// One committed row of a value import (`Activity::import_values`): the
/// activity the row matched and the values to apply onto it.
///
/// The client's match is authoritative — the rider may have re-pointed a row —
/// so the domain validates that the activity belongs to the caller and applies
/// the values; it does not re-derive the match.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ImportRow {
    /// The activity the row's values land on.
    pub activity_id: ActivityId,
    /// The values to commit onto it.
    pub values: ActivityValues,
}

/// The report of a Garmin CSV descend import (`Activity::csv2descend`):
/// the rows the domain matched against the user's activities and the rows
/// it skipped (no activity at the row's time). Each entry is a
/// human-readable description (`"{title} at {start}"`) for the UI to show.
///
/// The report is an **operation result**, not `Summary` state: the matched
/// activities' updated state still rides the stream frame (the caller's
/// `Summary` push), the report rides the HTTP response body (a `200 +
/// {good, bad}` object) — the client renders it, it is never merged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescendReport {
    /// The rows matched and updated.
    pub good: Vec<String>,
    /// The rows skipped (no matching activity).
    pub bad: Vec<String>,
}

/// The database's representation of an activity.
///
/// **Utc-offset normalization.** The database keeps `start` as a `timestamptz`
/// (a single instant) and the display offset in a separate `utc_offset`
/// column. On every read the store rounds that stored offset to the nearest
/// 30 minutes — [`round_offset`], truncation toward zero for negative
/// offsets — and re-expresses the instant in the rounded offset. The instant
/// never moves; only the offset label does. A start of `+5:45` is returned
/// as `+6:00`, `-5:45` as `-5:30`, and offsets already on a 30-minute
/// boundary come back unchanged. Every store adapter applies the same rule,
/// so domain code can rely on returned activities carrying a
/// 30-minute-granularity offset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    /// The primary key
    pub id: ActivityId,
    /// The athlete
    pub user_id: UserId,
    /// The activity type
    pub what: ActTypeId,
    /// This name of the activity.
    pub name: String,
    /// Start time
    #[serde(with = "time::serde::rfc3339")]
    pub start: OffsetDateTime,
    /// End time
    pub duration: i32,
    /// activity time
    pub time: Option<i32>,
    /// Covered distance
    pub distance: Option<i32>,
    /// Total climbing
    pub climb: Option<i32>,
    /// Total descending
    pub descend: Option<i32>,
    /// average energy output
    pub energy: Option<i32>,
    /// Which gear did she use?
    pub gear: Option<PartId>,
    /// The name of the recording device
    pub device_name: Option<String>,
    /// opaque identifier for the source file
    /// seems to start with "garmin" for garmin connect provided data
    pub external_id: Option<String>,
}

impl IdKeyed for Activity {
    type Key = ActivityId;
    fn key(&self) -> Self::Key {
        self.id.clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Factor {
    Add = 1,
    Sub = -1,
}

impl ActivityId {
    /// Read the activity with id self
    ///
    /// checks authorization
    async fn read_optional(
        &self,
        session: &dyn Session,
        store: &mut impl ActivityStore,
    ) -> TbResult<Option<Activity>> {
        let act = store.activity_read_by_id(self).await?;
        if let Some(act) = &act {
            session.check_owner(
                act.user_id,
                format!("User {} cannot access activity {}", session.user_id(), self),
            )?;
        }
        Ok(act)
    }

    /// Read the activity with id self
    ///
    /// checks authorization
    pub async fn read(
        &self,
        session: &dyn Session,
        store: &mut impl ActivityStore,
    ) -> TbResult<Activity> {
        self.read_optional(session, store)
            .await?
            .ok_or(crate::Error::NotFound(
                "activity does not exist".to_string(),
            ))
    }

    /// Delete the activity with id self
    /// and update part usage accordingly
    ///
    /// returns all affected parts  
    /// checks authorization  
    pub async fn delete(
        self,
        session: &dyn Session,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        info!("Deleting {self:?}");
        let mut res = self
            .read(session, store)
            .await?
            .register(Factor::Sub, store)
            .await?;
        store.activity_delete(&self).await?;
        // The deleted activity is reported as a None tombstone, so the
        // client's merge drops its row.
        res.activities.tombstone(self);
        Ok(res)
    }
}

impl Activity {
    /// Deletes a specific set of activities. The user-deletion cascade
    /// (ADR-0012) uses this: the caller already owns these activities.
    pub(crate) async fn delete_many(
        activities: &[Activity],
        store: &mut impl ActivityStore,
    ) -> TbResult<usize> {
        store.activities_delete(activities).await
    }

    /// create a new activity
    ///
    /// returns the activity and all affected parts  
    /// checks authorization  
    pub async fn upsert(
        self,
        user: &dyn Session,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        if let Some(old_activity) = self.id.read_optional(user, store).await? {
            old_activity.replace(self, store).await
        } else {
            user.check_owner(
                self.user_id,
                format!(
                    "user {} cannot create activity for user {}",
                    user.user_id(),
                    self.user_id
                ),
            )?;

            info!("Creating {:?}", self);
            let new = store.activity_create(self).await?;
            // let res = new.check_geartype(res, store)?;
            new.register(Factor::Add, store).await
        }
    }

    /// Update the activity with id self according to the data in NewActivity
    /// and update part usage accordingly
    ///
    /// returns all affected parts  
    /// checks authorization  
    pub(crate) async fn update(
        self,
        user: &dyn Session,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        self.id.read(user, store).await?.replace(self, store).await
    }

    async fn replace(
        self,
        new: Activity,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        info!("Updating {self:?}");
        let mut res = self.register(Factor::Sub, store).await?;

        let act = store.activity_update(new).await?;

        res += act.register(Factor::Add, store).await?;
        Ok(res)
    }

    /// Extract the usage out of an activity
    ///
    /// If the descend value is missing, assume descend = climb
    /// Account for Factor
    pub(crate) fn usage(&self) -> Usage {
        Usage {
            id: UsageId::default(),
            time: self.time.unwrap_or(0),
            distance: self.distance.unwrap_or(0),
            climb: self.climb.unwrap_or(0),
            descend: self.descend.unwrap_or_else(|| self.climb.unwrap_or(0)),
            energy: self.energy.unwrap_or(0),
            count: 1,
        }
    }

    /// find all activities for gear part in the given time frame
    ///
    /// if end is none it means for the whole future
    pub(crate) async fn find(
        gear: PartId,
        begin: OffsetDateTime,
        end: OffsetDateTime,
        store: &mut impl ActivityStore,
    ) -> TbResult<Vec<Activity>> {
        store
            .activities_find_by_gear_and_time(gear, begin, end)
            .await
    }

    /// Register or unregister an activity with the given factor.
    ///
    /// If the factor is `Factor::Add`, the activity is registered and the usage is added to the parts and attachments.
    /// If the factor is `Factor::Subtract`, the activity is unregistered and the usage is subtracted from the parts and attachments.
    ///
    /// Returns a summary of the affected parts, attachments, and activities.
    async fn register(
        self,
        factor: Factor,
        store: &mut (impl AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        trace!(
            "{} {:?}",
            if factor == Factor::Add {
                "Registering"
            } else {
                "Unregistering"
            },
            self
        );

        let usage = match factor {
            Factor::Add => self.usage(),
            Factor::Sub => -self.usage(),
        };

        let mut summary =
            Attachment::register_activity(self.gear, self.start, usage, store).await?;
        summary.activities.upsert(self);
        Ok(summary)
    }

    /// Get all activities for a given user.
    ///
    /// # Returns
    ///
    /// A `Vec` of `Activity` objects representing all activities for the given user.
    ///
    pub(crate) async fn get_all(
        user: &UserId,
        store: &mut impl ActivityStore,
    ) -> TbResult<Vec<Activity>> {
        store.activity_get_all(user).await
    }

    /// Apply a committed value import: every row's values land on the activity
    /// it matched, and the part usage is re-registered exactly as any activity
    /// change re-registers it.
    ///
    /// Returns the `Summary` of everything it touched — the updated activities
    /// and the parts and usages their new values account for.
    ///
    /// The commit is all-or-nothing: every row's activity is validated to
    /// belong to the caller before anything is written, and a row that does not
    /// (or whose activity is gone) fails the whole import with a
    /// [`Error::BadRequest`] naming the offending rows. The client's match is
    /// authoritative — this validates ownership and applies, it does not
    /// re-derive the match.
    ///
    /// `pub` because the store seam drives it over the real adapter (the
    /// accumulation of several rows' usage deltas in one transaction is a
    /// read-your-writes fact the canned `MockStore` cannot show).
    pub async fn import_values(
        rows: &[ImportRow],
        session: &dyn Session,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        // Validate every row before writing anything, so a stale or tampered
        // payload fails the whole commit and the error names every offending
        // row at once rather than one per attempt.
        let mut stored = Vec::with_capacity(rows.len());
        let mut offenders = Vec::new();
        for row in rows {
            match store.activity_read_by_id(&row.activity_id).await? {
                // A row whose activity is gone is not the caller's either: the
                // import does not distinguish the two, so a stale preview
                // cannot probe for activities that exist.
                None => offenders.push(row.activity_id.to_string()),
                Some(act) => {
                    // The session's ownership rule decides; the failure is
                    // collected (not raised) so every offending row is named
                    // in one error.
                    let owned = session
                        .check_owner(
                            act.user_id,
                            format!(
                                "User {} cannot import activity {}",
                                session.user_id(),
                                row.activity_id
                            ),
                        )
                        .is_ok();
                    if owned {
                        stored.push((row, act));
                    } else {
                        offenders.push(row.activity_id.to_string());
                    }
                }
            }
        }
        if !offenders.is_empty() {
            return Err(Error::BadRequest(format!(
                "activity import: rows reference activities that are not yours: {}",
                offenders.join(", ")
            )));
        }

        let mut summary = Summary::default();
        for (row, act) in stored {
            let updated = row.values.apply_to(&act);
            // The replace path unregisters the stored values and registers the
            // imported ones, so the usage moves with them.
            summary += act.replace(updated, store).await?;
        }
        Ok(summary)
    }

    pub(crate) async fn csv2descend(
        data: impl std::io::Read,
        user: &dyn Session,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<(Summary, DescendReport)> {
        #[derive(Debug, Deserialize)]
        struct Result {
            #[serde(rename = "Datum")]
            #[serde(alias = "Date")]
            start: String,
            #[serde(rename = "Titel")]
            #[serde(alias = "Title")]
            title: String,
            #[serde(alias = "Negativer Höhenunterschied")]
            #[serde(alias = "Abstieg gesamt")]
            #[serde(alias = "Total Descent")]
            descend: String,
            climb: Option<String>,
        }
        const FORMAT: &[::time::format_description::FormatItem] =
            format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
        let mut report = DescendReport {
            good: Vec::new(),
            bad: Vec::new(),
        };
        let mut summary = Summary::default();
        let mut rdr = csv::Reader::from_reader(data);

        for result in rdr.deserialize() {
            // The iterator yields Result<StringRecord, Error>, so we check the
            // error here.
            let record: Result = result.context("record")?;
            info!("{record:?}");
            let description = format!("{} at {}", record.title, record.start);
            let rstart = PrimitiveDateTime::parse(&record.start, FORMAT)
                .context("Could not parse start")?
                .assume_utc();
            let rdescend = record
                .descend
                .replace('.', "")
                .parse::<i32>()
                .context("Could not parse descend")?;
            let rclimb = match record.climb {
                Some(rclimb) => Some(
                    rclimb
                        .replace('.', "")
                        .parse::<i32>()
                        .context("Could not parse climb")?,
                ),
                None => None,
            };
            match match_and_update(store, user, rstart, rclimb, rdescend).await {
                Ok(res) => {
                    summary += res;
                    report.good.push(description);
                }
                Err(_) => {
                    warn!("skipped {description}");
                    report.bad.push(description);
                }
            }
        }
        Ok((summary, report))
    }

    pub(crate) async fn set_default_part(
        gear_id: PartId,
        user: &dyn Session,
        store: &mut (
                 impl ActivityStore + AttachmentStore + PartStore + ServiceStore + ShopStore + UsageStore
             ),
    ) -> TbResult<Summary> {
        let part = gear_id.part(user, store).await?;
        let types = part.what.act_types();
        let acts = store
            .activity_set_gear_if_null(user.user_id(), types, &gear_id)
            .await?;
        let mut summary = Summary::default();
        for act in acts {
            summary += act.register(Factor::Add, store).await?;
        }
        Ok(summary)
    }

    pub async fn rescan_all(
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<()> {
        warn!("rescanning all activities!");
        Usage::delete_all(store).await?;
        for a in store.activity_get_really_all().await? {
            debug!("registering activity {}", a.id);
            a.register(Factor::Add, store).await?;
        }
        warn!("Done rescanning");
        Ok(())
    }
}

async fn match_and_update(
    store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    user: &dyn Session,
    rstart: OffsetDateTime,
    rclimb: Option<i32>,
    rdescend: i32,
) -> TbResult<Summary> {
    let mut act = store.get_by_user_and_time(user.user_id(), rstart).await?;
    if let Some(rclimb) = rclimb {
        act.climb = Some(rclimb);
    }
    act.descend = Some(rdescend);
    act.update(user, store).await
}

#[cfg(test)]
mod activity_tests;

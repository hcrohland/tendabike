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

//! This module contains the implementation of the `Attachment` struct and its related functions.
//!
//! An attachment records that a part is attached to a gear at a certain time. Attachments can be hierarchical and are identified by part_id and attached time.
//!
//! This module also contains the implementation of the `Event` struct, which describes an attach or detach request.
//!

use log::{debug, trace};
use serde_derive::{Deserialize, Serialize};

use crate::traits::{AttachmentStore, PartStore, ServiceStore, UsageStore};

#[cfg(test)]
use crate::UserId;
use crate::{
    Activity, ActivityStore, Error, IdKeyed, MAX_TIME, Part, PartId, PartTypeId, Position, Service,
    Session, ShopStore, Summary, TbResult, Usage, UsageId, round_time,
};
use time::OffsetDateTime;

/// Timeline of attachments
///
/// * Every attachment of a part to a specified hook on a gear is an entry
/// * Start and end time are noted
///
/// One flat row per attached part (ADR-0003): `gear` is the top-level part
/// of the assembly (the part itself while loose), `hook` the type of the
/// part it is mounted on directly — the mount tree is derived from the rows,
/// not stored.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    /// the sub-part, which is attached to the hook
    pub part_id: PartId,
    /// when it was attached
    #[serde(with = "time::serde::rfc3339")]
    pub attached: OffsetDateTime,
    /// The top-level part of the assembly (the part itself while loose)
    pub gear: PartId,
    /// The type of the part this one is mounted on directly (the mount slot)
    pub hook: PartTypeId,
    /// The position of this attachment's place in the assembly: set for
    /// positioned types (one of the type's declared positions), absent for
    /// every other row. A property of the mounting, not the part.
    #[serde(default)]
    pub position: Option<Position>,
    /// when it was removed again, "none" means "still attached"
    #[serde(with = "time::serde::rfc3339")]
    pub detached: OffsetDateTime,
    // we do not accept theses values from the client!
    pub usage: UsageId,
}
/// Attachment with additional details
///
/// * the name is needed for attachments to parts which were sold
///   since the part will not be send to the client
/// * 'what' is an optimization
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentDetail {
    #[serde(flatten)]
    pub a: Attachment,
    name: String,
    what: PartTypeId,
}

impl AttachmentDetail {
    /// create a unique index for the attachment
    ///
    /// `part_id + "/" + attached` in epoch milliseconds — the same key format as the
    /// client's `Attachment.idx`, so the wire key names the client's map row directly.
    pub(crate) fn idx(&self) -> String {
        format!(
            "{}/{}",
            self.a.part_id,
            self.a.attached.unix_timestamp_nanos() / 1_000_000
        )
    }
}

impl IdKeyed for AttachmentDetail {
    type Key = String;
    fn key(&self) -> Self::Key {
        self.idx()
    }
}

impl Attachment {
    /// Deletes all attachments belonging to the given parts. The user-deletion
    /// cascade (ADR-0012) uses this: the caller already owns these parts, so
    /// no per-row check.
    pub(crate) async fn delete_by_parts(
        parts: &[Part],
        store: &mut impl AttachmentStore,
    ) -> TbResult<usize> {
        store.attachments_delete_by_parts(parts).await
    }

    /// Create a new attachment
    ///
    pub(crate) fn new(
        part_id: PartId,
        attached: OffsetDateTime,
        gear: PartId,
        hook: PartTypeId,
        position: Option<Position>,
        detached: OffsetDateTime,
    ) -> Self {
        Self {
            part_id,
            attached,
            gear,
            hook,
            position,
            detached,
            usage: UsageId::new(),
        }
    }
    /// return the calculated usage for the attachment
    async fn calculate_usage(&self, store: &mut impl ActivityStore) -> TbResult<Usage> {
        Ok(
            Activity::find(self.gear, self.attached, self.detached, store)
                .await?
                .into_iter()
                .fold(Usage::new(self.usage), |usage, act| usage + &act.usage()),
        )
    }

    pub(crate) async fn usage(&self, store: &mut impl UsageStore) -> TbResult<Usage> {
        self.usage.read(store).await
    }

    /// Move a single part to a new gear 'target' at a certain time
    ///
    /// `position` is the position the part takes in its new mounting: the
    /// caller decides (the parent's position when the assembly moves, the
    /// part's own when it is merely re-rooted).
    ///
    /// updates the summary with the changes
    /// returns the time the new attachment ends
    async fn shift(
        &self,
        time: OffsetDateTime,
        gear: PartId,
        position: Option<Position>,
        summary: &mut Summary,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<OffsetDateTime> {
        debug!("-- moving {} to {}", self.part_id, gear);
        *summary += self.detach(time, store).await?;
        attach_one(
            self.part_id,
            time,
            gear,
            self.hook,
            position,
            summary,
            store,
        )
        .await
    }

    /// change detached time for attachment
    ///
    /// * deletes the attachment for detached < attached
    /// * Does not check for collisions
    async fn detach(
        mut self,
        time: OffsetDateTime,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        trace!("detaching {} at {}", self.part_id, time);

        // delete the old attachment
        let res = self.delete(store).await?;
        if self.attached >= time {
            // if it was detached at or before the attach time, we do not need to create a new attachment
            return Ok(res);
        }

        // create a new attachment with the new detached time
        self.detached = time;
        Ok(res + self.create(store).await?)
    }

    /// register and store a new attachment
    //
    /// - recalculates the usage counters in the attached assembly
    /// - returns all affected parts
    pub(crate) async fn create(
        mut self,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        trace!("create {self:?}");

        // create the Usage for the attachement
        self.usage = UsageId::new();
        let usage = self.calculate_usage(store).await?;

        // add that usage to the part
        let part = self.part_id.update_timestamps(self.attached, store).await?;
        let mut usages = vec![part.usage().read(store).await? + &usage, usage];
        // store the attachment in the database
        let attachment = store
            .attachment_create(self)
            .await?
            .add_details(&part.name, part.what);

        // recalculate the service usages and append to usages
        usages.append(&mut Service::recalculate(part.id, self.attached, store).await?);

        // Store all usages.
        Usage::update_vec(&usages, store).await?;

        let mut summary = Summary::default();
        summary.parts.upsert(part);
        summary.attachments.upsert(attachment);
        summary.usages.upsert_all(usages);
        Ok(summary)
    }

    /// deletes an attachment with its side-effects
    ///
    /// - recalculates the usage counters in the attached assembly
    /// - returns all affected parts
    async fn delete(
        self,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        trace!("delete {self:?}");

        // delete the attachment on the db
        let att = AttachmentStore::attachment_delete(store, self).await?;
        let usage = -att.usage.delete(store).await?;

        // recalc service usages
        let mut usages = Service::recalculate(att.part_id, att.attached, store).await?;

        // adjust part usage
        usages.push(att.part_id.read(store).await?.usage().read(store).await? + &usage);

        // store all usages
        Usage::update_vec(&usages, store).await?;

        // the deleted attachment is reported as a None tombstone under its
        // idx key, so the client's merge drops its row
        let detail = att.add_details("", 0.into());
        let mut summary = Summary::default();
        summary.usages.upsert_all(usages);
        summary.attachments.tombstone(detail.key());
        Ok(summary)
    }

    /// add redundant details for client simplicity
    fn add_details(self, name: &str, what: PartTypeId) -> AttachmentDetail {
        AttachmentDetail {
            name: name.to_string(),
            what,
            a: self,
        }
    }

    /// add redundant details from database for client simplicity
    async fn read_details(self, store: &mut impl PartStore) -> TbResult<AttachmentDetail> {
        let part = self.part_id.read(store).await?;
        Ok(self.add_details(&part.name, part.what))
    }

    pub(crate) async fn activities_by_part(
        part: PartId,
        begin: OffsetDateTime,
        end: OffsetDateTime,
        store: &mut (impl ActivityStore + AttachmentStore),
    ) -> TbResult<Vec<Activity>> {
        use std::cmp::{max, min};
        let attachments = store.attachments_all_by_part(part).await?;
        let mut activities = Vec::new();
        for att in attachments {
            let begin = max(att.attached, begin);
            let end = min(att.detached, end);
            activities.append(&mut Activity::find(att.gear, begin, end, store).await?);
        }
        Ok(activities)
    }

    /// return all attachments with details for the parts in 'partlist'
    pub(crate) async fn for_part_with_usage(
        part: PartId,
        store: &mut (impl AttachmentStore + PartStore + UsageStore),
    ) -> TbResult<(Vec<AttachmentDetail>, Vec<Usage>)> {
        let atts = store.attachments_all_by_part(part).await?;

        let mut attachments = Vec::new();
        let mut usages = Vec::new();
        for att in atts {
            attachments.push(att.read_details(store).await?);
            usages.push(att.usage(store).await?);
        }
        Ok((attachments, usages))
    }

    /// Whether `part` is mounted on `gear` at `hook` at `time` — the
    /// attachment's mount point, not just that it is attached at all. A part
    /// with no attachment at `time` is not mounted on any gear.
    pub(crate) async fn attached_at(
        part: PartId,
        gear: PartId,
        hook: PartTypeId,
        time: OffsetDateTime,
        store: &mut impl AttachmentStore,
    ) -> TbResult<bool> {
        Ok(store
            .attachment_get_by_part_and_time(part, time)
            .await?
            .is_some_and(|a| a.gear == gear && a.hook == hook))
    }

    /// Whether `part` is mounted at `hook` carrying `position` at `time` —
    /// the position refinement of [`Self::attached_at`] for positioned
    /// types. When `gear` is given, the attachment must also be on that
    /// gear; a position-less mount (no position carried) never matches.
    pub(crate) async fn attached_at_position(
        part: PartId,
        gear: Option<PartId>,
        hook: PartTypeId,
        position: Position,
        time: OffsetDateTime,
        store: &mut impl AttachmentStore,
    ) -> TbResult<bool> {
        Ok(store
            .attachment_get_by_part_and_time(part, time)
            .await?
            .is_some_and(|a| {
                a.hook == hook && a.position == Some(position) && gear.is_none_or(|g| a.gear == g)
            }))
    }

    pub(crate) async fn register_activity(
        gear: Option<PartId>,
        start: OffsetDateTime,
        usage: Usage,
        store: &mut (impl AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        let gear = match gear {
            None => return Ok(Summary::default()),
            Some(x) => x,
        };

        // get all attachment usages and add usage to it
        let mut usages = Vec::new();
        let mut parts = Vec::new();

        let attachments = store.attachment_get_by_gear_and_time(gear, start).await?;
        for att in attachments.iter() {
            usages.push(att.usage);
        }

        // get all parts from attachments, add usage and modify last_used
        let partlist = attachments.iter().map(|a| a.part_id);
        // we need to add gear since it is not attached
        for part in partlist.chain([gear]) {
            let part = part.update_timestamps(start, store).await?;
            usages.push(part.usage());
            usages.append(&mut Service::get_usageids(part.id, start, store).await?);
            parts.push(part);
        }

        let usages = Usage::get_vec(&usages, store).await? + &usage;
        // store all updated usages
        Usage::update_vec(&usages, store).await?;
        let mut summary = Summary::default();
        summary.usages.upsert_all(usages);
        summary.parts.upsert_all(parts);
        Ok(summary)
    }

    async fn detach_assembly(
        self,
        time: OffsetDateTime,
        all: bool,
        store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
    ) -> TbResult<Summary> {
        debug!("-- detaching {} at {}", self.part_id, time);

        let mut summary = Summary::default();
        if all {
            shift_subparts(self.gear, self.part_id, time, &mut summary, store).await?;
        }
        // detach the part
        summary += self.detach(time, store).await?;
        Ok(summary)
    }
}

/// moves all subparts of 'from' to 'to' at 'time'
///
/// This is used when the part is detached with all subparts
///
///  # Updates the summary of the changes
async fn shift_subparts(
    from: PartId,
    to: PartId,
    time: OffsetDateTime,
    summary: &mut Summary,
    store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
) -> TbResult<()> {
    let sub_attachments = subattachments(to, from, time, store).await?;
    for attachment in sub_attachments {
        attachment
            .shift(time, to, attachment.position, summary, store)
            .await?;
    }
    Ok(())
}

/// find all subparts which are attached to target at self.time
async fn subattachments(
    part: PartId,
    gear: PartId,
    time: OffsetDateTime,
    store: &mut (impl AttachmentStore + PartStore),
) -> TbResult<Vec<Attachment>> {
    let types = part.read(store).await?.what.subtypes();
    store
        .assembly_get_by_types_time_and_gear(types, gear, time)
        .await
}

pub(crate) async fn subparts(
    part: PartId,
    time: OffsetDateTime,
    store: &mut (impl AttachmentStore + PartStore),
) -> TbResult<Vec<PartId>> {
    Ok(subattachments(part, part, time, store)
        .await?
        .into_iter()
        .map(|a| a.part_id)
        .collect())
}

/// create Attachment for one part according to self
///
/// * The part must not be attached somewhere at the event time
/// * Also the hook must not be occupied at the event time
/// * Detach time is adjusted according to later attachments
///
/// If the part is attached already to the same hook, the attachments are merged
///
/// returns all affected entities and the time the attachment ends or an error
async fn attach_one(
    part_id: PartId,
    time: OffsetDateTime,
    gear: PartId,
    hook: PartTypeId,
    position: Option<Position>,
    summary: &mut Summary,
    store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
) -> TbResult<OffsetDateTime> {
    // when does the current attachment end
    let mut end = MAX_TIME;
    // the time the current part will be detached
    // we need this to reattach subparts
    let mut det = MAX_TIME;

    let what = part_id.set_owner_and_shop(gear, store).await?.what;

    if let Some(next) = store
        .attachment_find_successor(part_id, gear, hook, time, what)
        .await?
    {
        trace!("successor at {}", next.attached);
        // something else is already attached to the hook
        // the new attachment ends when the next starts
        end = next.attached;
        det = next.attached;
    }

    if let Some(next) = store
        .attachment_find_later_attachment_for_part(part_id, time)
        .await?
        && end > next.attached
    {
        // is this attachment earlier than the previous one?
        if next.gear == gear && next.hook == hook {
            trace!("still attached until {}", next.detached);
            // the previous one is the real next so we keep 'det'!
            // 'next' will be replaced by 'self' but 'end' is taken from 'next'
            end = next.detached;
            *summary += next.delete(store).await?;
        } else {
            trace!(
                "changing gear/hook from {}/{} to {}/{}",
                gear, hook, next.gear, next.hook
            );
            // it is attached to a different hook later
            // the new attachment ends when the next starts
            end = next.attached;
            det = next.attached
        }
    }

    // try to merge previous attachment
    match store
        .attachment_find_part_attached_already(part_id, gear, hook, time)
        .await?
    {
        Some(prev) => {
            trace!("adjacent starting {}", prev.attached);
            *summary += prev.detach(end, store).await?
        }
        _ => {
            *summary += Attachment::new(part_id, time, gear, hook, position, end)
                .create(store)
                .await?;
        }
    }

    Ok(det)
}

/// Attach a part to a gear at a hook at the given time, and (with `all`)
/// reattach its subparts.
///
/// State space: the database allows two parts of the same type at the same
/// hook to overlap in time (e.g. two tires on one wheel) — nothing in the
/// schema or the store prevents it. The attach operation itself never
/// produces such a state: it first detaches the part already occupying the
/// hook at the attach time, so the new attachment replaces it, and it cuts
/// the new attachment off at the successor's start when another part of the
/// same type takes the hook later.
#[allow(clippy::too_many_arguments)] // the attach event's full shape, one argument each
pub async fn attach_assembly(
    user: &dyn Session,
    part: PartId,
    time: OffsetDateTime,
    gear: PartId,
    hook: PartTypeId,
    position: Option<Position>,
    all: bool,
    store: &mut (
             impl ActivityStore + AttachmentStore + PartStore + ServiceStore + ShopStore + UsageStore
         ),
) -> Result<Summary, Error> {
    let time = round_time(time);
    // check user
    let part = part.part(user, store).await?;
    let parttype = part.what.get()?;

    let geartypeid = gear.part(user, store).await?.what;

    if !parttype.hooks.contains(&hook) {
        return Err(Error::BadRequest(format!(
            "Type {} cannot be attached to hook {}",
            parttype.name, hook
        )));
    };
    if !(parttype.main == geartypeid || parttype.hooks.contains(&geartypeid)) {
        return Err(Error::BadRequest(format!(
            "Type {} cannot be attached to gear type {}",
            parttype.name,
            geartypeid
                .get()
                .map(|t| t.name)
                .unwrap_or_else(|_| format!("unknown type {geartypeid}"))
        )));
    };
    // Position validation and inheritance: a positioned type requires one of
    // its declared positions; if none is provided, it is inherited from the
    // parent (gear) when the parent's attachment carries one. A non-positioned
    // type rejects a position.
    let position = if parttype.positions.is_empty() {
        if position.is_some() {
            return Err(Error::BadRequest(format!(
                "Type {} has no position",
                parttype.name
            )));
        }
        None
    } else {
        match position {
            Some(p) if parttype.positions.contains(&p) => Some(p),
            Some(_) => {
                return Err(Error::BadRequest(format!(
                    "Type {} requires a position",
                    parttype.name
                )));
            }
            None => {
                // Inherit the position from the parent (gear) if it has one.
                let parent_position = store
                    .attachment_get_by_part_and_time(gear, time)
                    .await?
                    .and_then(|a| a.position);
                match parent_position {
                    Some(p) if parttype.positions.contains(&p) => Some(p),
                    _ => {
                        return Err(Error::BadRequest(format!(
                            "Type {} requires a position",
                            parttype.name
                        )));
                    }
                }
            }
        }
    };

    // Flat row model (ADR-0003): rows are stored against the assembly's
    // top-level gear. The part the caller physically mounted onto may itself
    // be mounted — walk up to the top-level part before writing. Validation
    // above ran against the passed gear (the physical mount); the resolution
    // only changes the stored gear, not what is accepted.
    let mut gear = gear;
    while let Some(row) = store.attachment_get_by_part_and_time(gear, time).await? {
        if row.gear == gear {
            // self row: the part is its own top-level while loose
            break;
        }
        gear = row.gear;
    }
    let mut summary = Summary::default();

    // detach part if it is attached already
    if let Some(attachment) = store.attachment_get_by_part_and_time(part.id, time).await? {
        debug!("detaching self assembly");
        summary += attachment.detach_assembly(time, all, store).await?;
    }

    // if there is a part attached to the gear at the hook, detach it —
    // only at the same position (positioned types) or unconditionally
    // (non-positioned types, where both are None).
    let attachment = store
        .attachment_find_part_of_type_at_hook_and_time(part.what, gear, hook, time)
        .await?;
    if let Some(attachment) = attachment
        && attachment.position == position
    {
        debug!("detaching predecessor assembly {}", attachment.part_id);
        summary += attachment.detach_assembly(time, all, store).await?;
    }

    // reattach the assembly
    debug!("- attaching assembly {} to {}", part.id, gear);
    let end = attach_one(part.id, time, gear, hook, position, &mut summary, store).await?;
    if all {
        let subparts = subattachments(part.id, part.id, time, store).await?;
        for attachment in subparts {
            let detached = attachment
                .shift(time, gear, position, &mut summary, store)
                .await?;
            if detached == end && end < attachment.detached {
                trace!(
                    "reattaching {} to {} at {}",
                    attachment.part_id, part.id, end
                );

                attach_one(
                    attachment.part_id,
                    end,
                    part.id,
                    attachment.hook,
                    position,
                    &mut summary,
                    store,
                )
                .await?;
            }
        }
    }
    Ok(summary)
}

pub(crate) async fn detach_assembly(
    user: &dyn Session,
    part_id: PartId,
    time: OffsetDateTime,
    all: bool,
    store: &mut (
             impl ActivityStore + AttachmentStore + PartStore + ServiceStore + ShopStore + UsageStore
         ),
) -> Result<Summary, Error> {
    let time = round_time(time);
    part_id.checkuser(user, store).await?;

    let attachment = store
        .attachment_get_by_part_and_time(part_id, time)
        .await?
        .ok_or(Error::NotFound("part not attached".into()))?;
    attachment.detach_assembly(time, all, store).await
}

pub(crate) async fn dispose_assembly(
    user: &dyn Session,
    part_id: PartId,
    time: OffsetDateTime,
    all: bool,
    store: &mut (
             impl ActivityStore + AttachmentStore + PartStore + ServiceStore + ShopStore + UsageStore
         ),
) -> Result<Summary, Error> {
    let time = round_time(time);

    part_id.checkuser(user, store).await?;

    let attachments = store.attachments_all_by_part(part_id).await?;

    if let Some(attachment) = attachments
        .iter()
        .find(|a| a.detached < MAX_TIME && a.detached > time)
    {
        return Err(Error::Conflict(format!(
            "Cannot dispose. {part_id} attached to {} after {time}",
            attachment.gear
        )));
    }

    let mut res = Summary::default();
    res.parts.upsert(part_id.dispose(time, store).await?);
    res += dispose_subparts(part_id, time, all, store).await?;

    Ok(res)
}

async fn dispose_subparts(
    part: PartId,
    time: OffsetDateTime,
    all: bool,
    store: &mut (impl ActivityStore + AttachmentStore + PartStore + ServiceStore + UsageStore),
) -> TbResult<Summary> {
    let sub_attachments = subattachments(part, part, time, store).await?;
    let mut res = Summary::default();
    for attachment in sub_attachments {
        let attachments = store.attachments_all_by_part(attachment.part_id).await?;
        if !all || attachments.iter().any(|a| a.attached > time) {
            debug!("-- detaching {}", attachment.part_id);
            res += attachment.detach(time, store).await?
        } else {
            res.parts
                .upsert(attachment.part_id.dispose(time, store).await?)
        }
    }
    Ok(res)
}

pub(crate) async fn recover_assembly(
    user: &dyn Session,
    part: PartId,
    all: bool,
    store: &mut (impl AttachmentStore + PartStore + ShopStore),
) -> Result<Summary, Error> {
    let mut res = Summary::default();
    if let Some(time) = part.part(user, store).await?.disposed_at {
        res.parts.upsert(part.restore(store).await?);
        if all {
            for attachment in subattachments(part, part, time, store).await? {
                res.parts.upsert(attachment.part_id.restore(store).await?);
            }
        }
        Ok(res)
    } else {
        Err(Error::BadRequest(format!("Part {part} is not disposed")))
    }
}

pub(crate) async fn is_attached(
    part: PartId,
    time: OffsetDateTime,
    store: &mut impl AttachmentStore,
) -> TbResult<bool> {
    Ok(store
        .attachment_get_by_part_and_time(part, time)
        .await?
        .is_some())
}

// ============================================================
// Phase 3: Unit Tests for Attachment Entity Methods
// ============================================================
#[cfg(test)]
mod attachment_tests;

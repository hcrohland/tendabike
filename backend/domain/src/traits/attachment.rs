use time::OffsetDateTime;

use crate::{Attachment, PartId, PartTypeId, Position, TbResult};

/// This trait defines methods for storing and retrieving attachments.
#[async_trait::async_trait]
pub trait AttachmentStore {
    /// Create a new attachment.
    async fn attachment_create(&mut self, att: Attachment) -> TbResult<Attachment>;

    /// Delete an attachment.
    ///
    /// The row is addressed by part + attach time — the database's key;
    /// the other fields of the argument are not part of the identity.
    async fn attachment_delete(&mut self, att: Attachment) -> TbResult<Attachment>;

    /// Deletes an array of attachments
    ///
    /// # Arguments
    ///
    /// * `attachments` - A Vector of attachments to delete
    ///
    /// # Returns
    ///
    /// Returns a `Result` containing the number of deleted activities or an error if the operation fails.
    async fn attachments_delete_by_parts(&mut self, parts: &[crate::Part]) -> TbResult<usize>;

    /// Get all attachments for a given gear and time.
    async fn attachment_get_by_gear_and_time(
        &mut self,
        act_gear: PartId,
        start: OffsetDateTime,
    ) -> TbResult<Vec<Attachment>>;

    /// Get all attachments for a list of part IDs.
    async fn attachments_all_by_part(&mut self, id: PartId) -> TbResult<Vec<Attachment>>;

    /// Get an attachment for a given part and time.
    async fn attachment_get_by_part_and_time(
        &mut self,
        pid: PartId,
        time: OffsetDateTime,
    ) -> TbResult<Option<Attachment>>;

    /// Get all attachments for a given set of part types, gear, slot, and
    /// time — the subpart lookup of the assembly at that slot.
    async fn assembly_get_by_types_gear_position_and_time(
        &mut self,
        types: Vec<crate::PartTypeId>,
        gear: PartId,
        position: Position,
        time: OffsetDateTime,
    ) -> TbResult<Vec<Attachment>>;

    /// Find an attachment for a given part type, gear, slot, and time.
    async fn attachment_find_part_of_type_at_position_and_time(
        &mut self,
        what: PartTypeId,
        gear: PartId,
        position: Position,
        time: OffsetDateTime,
    ) -> TbResult<Option<Attachment>>;

    /// Find the attachment that succeeds a given part.
    ///
    /// The successor: another part, of the same type, at the same slot,
    /// attached later — the part's own later rows never count.
    async fn attachment_find_successor(
        &mut self,
        part_id: PartId,
        gear: PartId,
        position: Position,
        time: OffsetDateTime,
        what: PartTypeId,
    ) -> TbResult<Option<Attachment>>;

    /// Find the attachment that is attached to a given part after a given time.
    async fn attachment_find_later_attachment_for_part(
        &mut self,
        part_id: PartId,
        time: OffsetDateTime,
    ) -> TbResult<Option<Attachment>>;

    /// Find the attachment that is already attached to a given part just before a given time.
    ///
    /// The adjacent-merge trigger: the row of this part at this gear and
    /// slot whose detach time is exactly the given time.
    async fn attachment_find_part_attached_already(
        &mut self,
        part_id: PartId,
        gear: PartId,
        position: Position,
        time: OffsetDateTime,
    ) -> TbResult<Option<Attachment>>;
}

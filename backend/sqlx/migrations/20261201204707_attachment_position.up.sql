-- The position of the attachment's place in the assembly: front or rear,
-- set for positioned types (declared per type in the registry), NULL for
-- every other row. A property of the mounting, not the part.
ALTER TABLE attachments
ADD COLUMN position TEXT;

ALTER TABLE attachments
ADD CONSTRAINT attachments_position_check CHECK (position IN ('front', 'rear'));

COMMENT ON COLUMN attachments.position IS 'Mount position of the attachment: front or rear, for positioned types';

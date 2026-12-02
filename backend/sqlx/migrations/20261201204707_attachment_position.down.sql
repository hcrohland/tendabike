ALTER TABLE attachments
DROP CONSTRAINT attachments_position_check;

ALTER TABLE attachments
DROP COLUMN position;

-- The lifecycle is derived from the kind at read/serialization time; the
-- column is redundant.
ALTER TABLE notifications DROP COLUMN lifecycle;

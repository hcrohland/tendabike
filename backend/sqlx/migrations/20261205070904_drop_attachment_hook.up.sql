-- Drop the hook column: the attachment point is (gear, position) everywhere.
-- The slot back-fill (20261204221002) made the position authoritative on
-- every attachment row and service plan, and the type registry derives the
-- row's parent type from (part type, slot) — nothing reads the column
-- anymore. It was redundant denormalization of the registry's shape.
ALTER TABLE attachments
DROP COLUMN hook;

ALTER TABLE service_plans
DROP COLUMN hook;

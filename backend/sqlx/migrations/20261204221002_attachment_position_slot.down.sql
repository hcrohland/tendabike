-- Reverse the wheel-slot back-fill. The hook column was never modified by the
-- up migration (it stays authoritative), so the reversal resets the position
-- to NULL on exactly the rows the up migration set, leaving pre-existing
-- positions (the positioned types, e.g. brakes) intact.

-- Wheel-hooked attachment rows: reset the slot derived from the hook.
UPDATE attachments
SET position = NULL
WHERE hook IN (2, 5);

-- Wheel rows: reset the slot derived from the part's type.
UPDATE attachments a
SET position = NULL
FROM parts p
WHERE a.part_id = p.id
  AND p.what IN (2, 5);

-- Single rows: reset the slot assigned to the remaining nulls.
UPDATE attachments
SET position = NULL
WHERE position = 'single';

-- Wheel-hooked service plans: reset the slot.
UPDATE service_plans
SET position = NULL
WHERE hook IN (2, 5);

-- Revert the position check to front/rear.
ALTER TABLE attachments
DROP CONSTRAINT attachments_position_check;

ALTER TABLE attachments
ADD CONSTRAINT attachments_position_check CHECK (position IN ('front', 'rear'));

COMMENT ON COLUMN attachments.position IS 'Mount position of the attachment: front or rear, for positioned types';

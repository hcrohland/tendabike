-- Back-fill the slot (position) onto every attachment row and every
-- wheel-hooked service plan, from the old hook values and the wheel types.
--
-- Generalizes the earlier brake-position consolidation to wheels: the
-- attachment point becomes (gear, position), and the position is no longer
-- optional. Every row ends with a slot:
--   - a row hooking the front wheel (2) -> front
--   - a row hooking the rear wheel (5)  -> rear
--   - a wheel row takes its slot from the part's type (front wheel -> front,
--     rear wheel -> rear); a wheel row hooks the bike (hook 1), so the
--     hook-based steps do not reach it
--   - every remaining row without a slot -> single
-- Service plans: a plan hooking the front wheel -> front, the rear wheel ->
-- rear, any other hook stays slot-less (NULL).
--
-- The hook column is NOT dropped: it stays authoritative until the code stops
-- reading it (the slot is added alongside it). No part type is remapped.
-- Pre-existing positions (the positioned types, e.g. brakes) are preserved.

-- Widen the position check to accept `single` (before back-filling it).
ALTER TABLE attachments
DROP CONSTRAINT attachments_position_check;

ALTER TABLE attachments
ADD CONSTRAINT attachments_position_check CHECK (position IN ('front', 'rear', 'single'));

COMMENT ON COLUMN attachments.position IS 'Mount position of the attachment: front, rear, or single';

-- Attachment rows hooking a wheel: the slot is the wheel's side.
UPDATE attachments
SET position = 'front'
WHERE hook = 2
  AND position IS NULL;

UPDATE attachments
SET position = 'rear'
WHERE hook = 5
  AND position IS NULL;

-- Wheel rows: the slot comes from the part's type.
UPDATE attachments a
SET position = 'front'
FROM parts p
WHERE a.part_id = p.id
  AND p.what = 2
  AND a.position IS NULL;

UPDATE attachments a
SET position = 'rear'
FROM parts p
WHERE a.part_id = p.id
  AND p.what = 5
  AND a.position IS NULL;

-- Every remaining attachment row without a slot is single.
UPDATE attachments
SET position = 'single'
WHERE position IS NULL;

-- Service plans hooking a wheel: the slot is the wheel's side. Plans hooking
-- any other type stay slot-less.
UPDATE service_plans
SET position = 'front'
WHERE hook = 2
  AND position IS NULL;

UPDATE service_plans
SET position = 'rear'
WHERE hook = 5
  AND position IS NULL;

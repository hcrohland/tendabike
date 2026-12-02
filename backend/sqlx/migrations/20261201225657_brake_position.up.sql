-- Consolidate the front/rear brake types onto the single positioned brake
-- type (id 7). The rear-brake type (id 8) is retired; its id is left as a
-- gap, not renumbered.
--
-- Existing data is re-pointed in one atomic step, with the position
-- back-filled from the old type (front-type -> front, rear-type -> rear)
-- throughout. The back-fill runs before the re-point, while the old
-- distinguishable type/hook values are still present.
--
-- The attachment row carries no `what` column: a part's type comes from the
-- `parts` table via `part_id`, so the brake-part back-fill joins on it. Only
-- the brake pad (what 6) hooks onto a brake, so a brake-pad row is the only
-- row whose `hook` is a brake type.

-- Brake-part attachment rows: back-fill the position from the old part type.
UPDATE attachments a
SET position = 'front'
FROM parts p
WHERE a.part_id = p.id
  AND p.what = 7
  AND a.position IS NULL;

UPDATE attachments a
SET position = 'rear'
FROM parts p
WHERE a.part_id = p.id
  AND p.what = 8
  AND a.position IS NULL;

-- Brake-pad attachment rows: back-fill the position from the old hook.
UPDATE attachments
SET position = 'front'
WHERE hook = 7
  AND position IS NULL;

UPDATE attachments
SET position = 'rear'
WHERE hook = 8
  AND position IS NULL;

-- Re-point the rear brake parts onto the single brake type.
UPDATE parts
SET what = 7
WHERE what = 8;

-- Re-point the rear brake-pad attachment hooks onto the single brake hook.
UPDATE attachments
SET hook = 7
WHERE hook = 8;

-- Service plans that targeted the old front/rear brake types: back-fill the
-- position from the old type, then re-point onto the single brake type.
UPDATE service_plans
SET position = 'front'
WHERE what = 7
  AND position IS NULL;

UPDATE service_plans
SET position = 'rear'
WHERE what = 8
  AND position IS NULL;

UPDATE service_plans
SET what = 7
WHERE what = 8;

-- Service plans that targeted brake pads on the old front/rear brake hooks:
-- back-fill the position from the old hook, then re-point onto the single
-- brake hook.
UPDATE service_plans
SET position = 'front'
WHERE what = 6
  AND hook = 7
  AND position IS NULL;

UPDATE service_plans
SET position = 'rear'
WHERE what = 6
  AND hook = 8
  AND position IS NULL;

UPDATE service_plans
SET hook = 7
WHERE what = 6
  AND hook = 8;

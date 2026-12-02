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

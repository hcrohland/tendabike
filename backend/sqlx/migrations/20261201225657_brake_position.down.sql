-- Reverse the brake consolidation: split the single brake type (id 7) back
-- into the front brake (id 7) and rear brake (id 8) types. The back-filled
-- position is the discriminator: a rear-positioned brake was the rear-brake
-- type, a front-positioned one the front-brake type.
--
-- Best-effort: a part re-mounted at a different position after the migration
-- cannot be restored unambiguously, so the latest position wins.

-- Brake parts: rear-positioned brake parts become rear brake parts.
UPDATE parts p
SET what = 8
FROM (
    SELECT DISTINCT part_id
    FROM attachments
    WHERE position = 'rear'
) r
WHERE p.id = r.part_id
  AND p.what = 7;

-- Brake-pad attachment hooks: rear-positioned pads hook onto the rear brake.
UPDATE attachments
SET hook = 8
WHERE what = 6
  AND hook = 7
  AND position = 'rear';

-- Service plans: rear-positioned brake plans target the rear brake.
UPDATE service_plans
SET what = 8
WHERE what = 7
  AND position = 'rear';

-- Service plans: rear-positioned brake-pad plans hook onto the rear brake.
UPDATE service_plans
SET hook = 8
WHERE what = 6
  AND hook = 7
  AND position = 'rear';

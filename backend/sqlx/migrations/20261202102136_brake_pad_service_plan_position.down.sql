-- Reverse: rear-positioned brake-pad service plans hook onto the rear brake.
UPDATE service_plans
SET hook = 8
WHERE what = 6
  AND hook = 7
  AND position = 'rear';

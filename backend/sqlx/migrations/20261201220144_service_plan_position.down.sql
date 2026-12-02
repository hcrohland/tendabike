ALTER TABLE service_plans
DROP CONSTRAINT IF EXISTS service_plans_position_check;

ALTER TABLE service_plans
DROP COLUMN IF EXISTS position;

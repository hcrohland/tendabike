-- The position a service plan targets: refines the plan's hook for positioned
-- types. NULL means the plan covers the whole type (all positions).
ALTER TABLE service_plans
ADD COLUMN position TEXT;

ALTER TABLE service_plans
ADD CONSTRAINT service_plans_position_check CHECK (position IN ('front', 'rear'));

COMMENT ON COLUMN service_plans.position IS 'Position the plan targets: front or rear, for positioned types; NULL covers the whole type';

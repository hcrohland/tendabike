-- Move the onboarding status onto the per-driver user tables: the lifecycle
-- is provider-owned (spec #1131, ADR-0022), and the column follows the
-- logical ownership onto the driver's user row. The new column defaults to
-- pending (0) — the lifecycle's initial state, which the login upsert's
-- driver-row create picks up. The existing values backfill from the users
-- table (0 = pending, 2 = initial-sync-postponed, 99 = completed); the users
-- column drops once every driver row carries its own.
ALTER TABLE strava_users ADD COLUMN onboarding_status integer NOT NULL DEFAULT 0;
ALTER TABLE icu_users ADD COLUMN onboarding_status integer NOT NULL DEFAULT 0;

UPDATE strava_users su
SET onboarding_status = u.onboarding_status
FROM users u
WHERE u.id = su.tendabike_id;

UPDATE icu_users iu
SET onboarding_status = u.onboarding_status
FROM users u
WHERE u.id = iu.tbid;

ALTER TABLE users DROP COLUMN onboarding_status;

COMMENT ON COLUMN strava_users.onboarding_status IS 'Onboarding status: 0 pending, 2 initial-sync-postponed, 99 completed';
COMMENT ON COLUMN icu_users.onboarding_status IS 'Onboarding status: 0 pending, 2 initial-sync-postponed, 99 completed';
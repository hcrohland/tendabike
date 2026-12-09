-- Move the onboarding status back onto the users table: re-add the column
-- (defaulting to pending — the lifecycle's initial state, not the old
-- DEFAULT 99 backfill value), restore the values best-effort from the driver
-- tables (a user has one provider row by convention; the COALESCE takes the
-- Strava row's status, then the icu row's, then pending for a user with
-- neither), then drop the driver columns.
ALTER TABLE users ADD COLUMN onboarding_status integer NOT NULL DEFAULT 0;

UPDATE users u
SET onboarding_status = COALESCE(
    (SELECT su.onboarding_status FROM strava_users su WHERE su.tendabike_id = u.id),
    (SELECT iu.onboarding_status FROM icu_users iu WHERE iu.tbid = u.id),
    0
);

ALTER TABLE strava_users DROP COLUMN onboarding_status;
ALTER TABLE icu_users DROP COLUMN onboarding_status;

COMMENT ON COLUMN users.onboarding_status IS 'Onboarding status: 0 pending, 2 initial-sync-postponed, 99 completed';
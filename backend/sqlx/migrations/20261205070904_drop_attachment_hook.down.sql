-- Re-create the hook column and re-derive it from (part type, slot) via the
-- type registry: the row's hook is the parent type of the part's type at the
-- row's slot. The registry is configuration (ADR-0004), so the mapping is
-- inlined here from it; a part type the mapping does not cover leaves its
-- hook NULL, and the NOT NULL re-assertion below fails the rollback loudly
-- instead of writing a guessed value.
ALTER TABLE attachments
ADD COLUMN hook integer;

UPDATE attachments a
SET hook = CASE
    -- Sided parts: the slot picks the parent's side.
    WHEN p.what = 3 AND a.position = 'front' THEN 2  -- tire -> front wheel
    WHEN p.what = 3 AND a.position = 'rear' THEN 5   -- tire -> rear wheel
    WHEN p.what = 15 AND a.position = 'front' THEN 2 -- brake rotor -> front wheel
    WHEN p.what = 15 AND a.position = 'rear' THEN 5  -- brake rotor -> rear wheel
    WHEN p.what = 9 THEN 5                           -- cassette -> rear wheel
    WHEN p.what = 6 THEN 7                           -- brake pad -> brake
    WHEN p.what = 22 THEN 21                         -- bulb -> light (development-only)
    WHEN p.what = 11 THEN 10                         -- saddle -> seat post
    WHEN p.what = 14 THEN 13                         -- chainring -> crank
    WHEN p.what = 18 THEN 13                         -- pedal -> crank
    WHEN p.what = 309 THEN 302                       -- binding -> snowboard
    WHEN p.what IN (2, 5, 7, 21) THEN 1              -- wheel, brake, light (development-only) -> bike
    WHEN p.what IN (4, 10, 12, 13, 16, 17, 19, 20) THEN 1 -- the single-slot rest -> bike
END
FROM parts p
WHERE a.part_id = p.id;

-- Every pre-migration attachment row carried a hook.
ALTER TABLE attachments
ALTER COLUMN hook SET NOT NULL;

-- The single slot is this migration's vocabulary: map it back to the
-- pre-migration NULL position.
UPDATE attachments
SET position = NULL
WHERE position = 'single';

ALTER TABLE attachments
DROP CONSTRAINT attachments_position_check;

ALTER TABLE attachments
ADD CONSTRAINT attachments_position_check CHECK (position IN ('front', 'rear'));

COMMENT ON COLUMN attachments.hook IS 'Attachment point/hook type identifier';

-- Service plans: a wheel-side slot restores the wheel hook; a slot-less plan
-- carried no hook.
ALTER TABLE service_plans
ADD COLUMN hook integer;

UPDATE service_plans
SET hook = 2
WHERE position = 'front';

UPDATE service_plans
SET hook = 5
WHERE position = 'rear';

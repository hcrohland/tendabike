ALTER TABLE notifications ADD COLUMN lifecycle TEXT NOT NULL CHECK (lifecycle IN ('transient', 'persistent'));

-- The shop-scoped notifications (sub_request, sub_cancelled, part_registered,
-- part_unregistered) carry the shop they are about (id + name) and, for the
-- part kinds, the part name — as plain values on the row, not entity refs.
ALTER TABLE notifications ADD COLUMN shop_id INT;
ALTER TABLE notifications ADD COLUMN shop_name TEXT;
ALTER TABLE notifications ADD COLUMN part_name TEXT;

-- The places each account marked in its books and comics.
CREATE TABLE bookmarks (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id     INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  name        TEXT NOT NULL,
  position_ms INTEGER NOT NULL,
  created_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX bookmarks_of ON bookmarks (account_id, item_id, position_ms);
CREATE INDEX bookmarks_item ON bookmarks (item_id);

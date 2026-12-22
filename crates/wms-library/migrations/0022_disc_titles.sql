-- Where each account got to in each title of a disc that holds several, such as a series disc's episodes, and which
-- it has seen. The item itself keeps its own place in `progress`.
CREATE TABLE disc_titles (
  account_id  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id     INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  title       INTEGER NOT NULL,
  -- Its place among the disc's episodes, from 1.
  episode     INTEGER NOT NULL,
  position_ms INTEGER NOT NULL DEFAULT 0,
  runtime_ms  INTEGER,
  seen        INTEGER NOT NULL DEFAULT 0,
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (account_id, item_id, title)
) STRICT, WITHOUT ROWID;
CREATE INDEX disc_titles_item ON disc_titles (item_id);

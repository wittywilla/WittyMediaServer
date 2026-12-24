-- The canvas each title has, so that a list says so without looking at any file, and the small ready-to-loop copy made
-- of it. key says which clip and which part of it (songs of one folder share a key, and so one copy). ready is the
-- copy's file name in the canvases' folder; NULL until it is made, empty when it couldn't be. place is whose clip it
-- is: 0 the title's own, 1 its album folder's, 2 its show's or season's.
CREATE TABLE canvases (
  item_id INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  place   INTEGER NOT NULL,
  key     TEXT NOT NULL,
  ready   TEXT
);
CREATE INDEX canvases_pending ON canvases (item_id) WHERE ready IS NULL;
CREATE INDEX canvases_ready ON canvases (ready);

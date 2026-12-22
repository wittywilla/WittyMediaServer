-- What the player does with a range someone set by hand: button, auto or mark ('' is the kind's own way).
ALTER TABLE markers ADD COLUMN action TEXT NOT NULL DEFAULT '';

-- The part of a title's canvas to loop. `clip` is the clip it was set on: on another clip it means nothing.
CREATE TABLE canvas_loops (
  item_id  INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  clip     TEXT NOT NULL,
  start_ms INTEGER NOT NULL,
  end_ms   INTEGER NOT NULL
) STRICT;

-- The TMDB title a check of the listings found an unmatched title to be, so its offers can be read again.
ALTER TABLE listing_checks ADD COLUMN tmdb_kind TEXT NOT NULL DEFAULT '';
ALTER TABLE listing_checks ADD COLUMN tmdb_id TEXT NOT NULL DEFAULT '';

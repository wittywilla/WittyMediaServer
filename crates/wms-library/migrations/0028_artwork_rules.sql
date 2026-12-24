-- Which rules for local pictures a library's posters and backdrops were last chosen by. A scan of a library that is
-- behind looks at them once more.
CREATE TABLE library_artwork_rules (
    library_id INTEGER PRIMARY KEY,
    rules      INTEGER NOT NULL
);

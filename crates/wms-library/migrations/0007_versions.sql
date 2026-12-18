-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Another copy of a film (a 4K one beside a 1080p one, a director's cut): an item that is a version of a main item. It
-- keeps its own files and is played from its own item, but lists show only the main one. One level: a version has no
-- versions of its own. Extras are not here: they are items of kind 'extra' held by the film or show they belong to.
CREATE TABLE item_versions (
  item_id    INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  main_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  -- What tells it from the main one, at most 80 characters ("4K", "Director's cut").
  label      TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX item_versions_main ON item_versions (main_id, created_at, item_id);

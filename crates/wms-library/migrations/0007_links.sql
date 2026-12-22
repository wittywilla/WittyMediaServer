-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- A title attached to another: an extra of a film, an episode or a show (a trailer, a featurette), or another copy of a
-- film (a 4K one beside a 1080p one, a director's cut: a version). An attached title keeps its own files and is played
-- from its own item, but lists show only the title it is attached to. There is one level: what is attached has nothing
-- attached to it, and what holds attachments is not attached itself. Extras a scan finds in a folder of a film are items
-- of kind 'extra' held by it (parent_id) instead; this is for what a person attached by hand, or a module said.
CREATE TABLE item_links (
  item_id    INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  link       TEXT NOT NULL CHECK (link IN ('extra', 'version')),
  -- What the title attaches to: a film or video, or for an extra a show.
  main_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  -- For an extra: trailer, featurette, behind-the-scenes, deleted-scene, interview, short or other.
  extra_type TEXT NOT NULL DEFAULT '',
  -- What tells a version from the main one ("4K", "Director's cut"), at most 80 characters.
  label      TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX item_links_main ON item_links (main_id, link, created_at, item_id);

-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- A list in order of name is sorted as a reader would, capitals or not, and can be started at a letter: both go along
-- this index.

CREATE INDEX items_names ON items (library_id, sort_title COLLATE NOCASE);

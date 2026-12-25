-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- What a library's page asks for over and over, found without reading every episode and song the library holds.

-- The titles at a library's top: films, shows, artists, books.
CREATE INDEX items_top ON items (library_id, sort_title) WHERE parent_id IS NULL;
-- The genres a library's titles are written with. Seasons, episodes and songs without genres of their own aren't in it.
CREATE INDEX items_genres ON items (library_id, genres) WHERE genres <> '[]';

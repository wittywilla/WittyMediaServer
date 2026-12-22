-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Songs tied to their music videos (LIB-099). A matching round writes what it finds with an empty `by`; what an
-- administrator tied or untied by hand keeps their name there and is never changed by a round.
CREATE TABLE music_links (
  song_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  video_id   INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  -- tied, suggested or untied (a pair someone parted: no round ties it again).
  state      TEXT NOT NULL CHECK (state IN ('tied', 'suggested', 'untied')),
  -- isrc, recording, name, close or hand.
  how        TEXT NOT NULL,
  -- Where the song starts in the video, in milliseconds, within ten minutes either way; NULL when they do not line up.
  sync_ms    INTEGER,
  by         TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (song_id, video_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX music_links_video ON music_links (video_id, state);

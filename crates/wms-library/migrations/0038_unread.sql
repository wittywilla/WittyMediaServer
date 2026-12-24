-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Why a file couldn't be read, in words with the next step. NULL when it was read, or wasn't tried.
ALTER TABLE media_files ADD COLUMN unread TEXT;
-- Files that were tried without a word of it are read once more, so that each gets its reason.
UPDATE media_files SET read_at = 0 WHERE probe IS NULL AND item_id IN
  (SELECT id FROM items WHERE kind IN ('movie', 'video', 'episode', 'extra', 'track'));

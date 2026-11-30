-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
--
-- The database as 0.8.0-alpha left it (internal/db/schema080.go): main 40, WittyTV 9, metadata 14,
-- music 2, library conversion 3 and games 9 steps, as SQLite wrote them down after running them on an
-- empty file. Generated once; never edit it. A change to the database is a new step in its list.

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE users (
	   id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, password_hash TEXT NOT NULL,
	   is_admin INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, kind TEXT NOT NULL DEFAULT 'adult', restrictions TEXT, ui TEXT, password_weak INTEGER, totp_secret TEXT, totp_on INTEGER NOT NULL DEFAULT 0, totp_last INTEGER NOT NULL DEFAULT 0, recovery_codes TEXT, display_name TEXT NOT NULL DEFAULT '', show_username INTEGER NOT NULL DEFAULT 0, avatar TEXT NOT NULL DEFAULT '');
CREATE TABLE sessions (
	   token TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, device TEXT, last_seen INTEGER, last_ip TEXT, last_where TEXT, last_via TEXT, home_only INTEGER NOT NULL DEFAULT 0, plain_away INTEGER NOT NULL DEFAULT 0);
CREATE TABLE libraries (
	   id INTEGER PRIMARY KEY, name TEXT NOT NULL, type TEXT NOT NULL, created_at INTEGER NOT NULL,
	   last_scan_at INTEGER, scanning INTEGER NOT NULL DEFAULT 0, console TEXT, show_main INTEGER NOT NULL DEFAULT 0, read_only INTEGER NOT NULL DEFAULT 0, foreign_nfo INTEGER NOT NULL DEFAULT 1);
CREATE TABLE library_paths (
	   id INTEGER PRIMARY KEY, library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE, path TEXT NOT NULL);
CREATE TABLE items (
	   id INTEGER PRIMARY KEY,
	   library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
	   kind TEXT NOT NULL,             -- video | dvd-iso | dvd-folder
	   path TEXT NOT NULL,
	   title TEXT NOT NULL, sort_title TEXT NOT NULL, year INTEGER, overview TEXT,
	   tagline TEXT, genres TEXT, rating REAL, content_rating TEXT, studio TEXT, runtime_sec REAL,
	   poster TEXT, backdrop TEXT,
	   container TEXT, video_codec TEXT, width INTEGER, height INTEGER, audio_langs TEXT, sub_langs TEXT,
	   disc_json TEXT,                 -- cached DVD structure summary
	   provider TEXT, provider_id TEXT,
	   size_bytes INTEGER, mtime INTEGER,
	   added_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
	   missing INTEGER NOT NULL DEFAULT 0, show_id INTEGER REFERENCES shows(id) ON DELETE SET NULL, season INTEGER, episode INTEGER, episode_end INTEGER, aired TEXT, play_mode TEXT, insert_fx TEXT, intro_start REAL, intro_end REAL, min_age INTEGER, artist TEXT, album TEXT, album_artist TEXT, track INTEGER, disc_no INTEGER, reading TEXT, console TEXT, cd_disc INTEGER, alt_titles TEXT,
	   UNIQUE(library_id, path));
CREATE TABLE progress (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   position_sec REAL NOT NULL, duration_sec REAL NOT NULL, watched INTEGER NOT NULL DEFAULT 0,
	   disc_title INTEGER, updated_at INTEGER NOT NULL, PRIMARY KEY(user_id, item_id));
CREATE TABLE schema (version INTEGER NOT NULL);
CREATE TABLE shows (
	   id INTEGER PRIMARY KEY,
	   library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
	   path TEXT NOT NULL,             -- show folder
	   title TEXT NOT NULL, sort_title TEXT NOT NULL, year INTEGER, overview TEXT,
	   genres TEXT, rating REAL, content_rating TEXT, network TEXT, status TEXT,
	   poster TEXT, backdrop TEXT, provider TEXT, provider_id TEXT,
	   added_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
	   missing INTEGER NOT NULL DEFAULT 0, intro_start REAL, intro_end REAL, view TEXT, min_age INTEGER, air_days TEXT, air_time TEXT,
	   UNIQUE(library_id, path));
CREATE TABLE seasons (
	   show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
	   number INTEGER NOT NULL, title TEXT, overview TEXT, poster TEXT,
	   PRIMARY KEY(show_id, number));
CREATE TABLE podcasts (
	   id INTEGER PRIMARY KEY, library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
	   url TEXT NOT NULL, title TEXT NOT NULL, author TEXT, image TEXT, description TEXT,
	   last_checked INTEGER, auto_download INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL,
	   UNIQUE(library_id, url));
CREATE TABLE annotations (
	   id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   kind TEXT NOT NULL, chapter INTEGER NOT NULL, pos REAL NOT NULL,
	   quote TEXT NOT NULL DEFAULT '', prefix TEXT NOT NULL DEFAULT '', suffix TEXT NOT NULL DEFAULT '',
	   color TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '', data TEXT NOT NULL DEFAULT '',
	   created_at INTEGER NOT NULL);
CREATE TABLE photo_meta (
	   item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
	   library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
	   taken_at INTEGER NOT NULL, ym INTEGER NOT NULL, folder TEXT NOT NULL DEFAULT '',
	   make TEXT, model TEXT, lens TEXT, fnumber REAL, exposure TEXT, iso INTEGER, focal REAL,
	   orientation INTEGER NOT NULL DEFAULT 0, lat REAL, lon REAL, alt REAL,
	   raw INTEGER NOT NULL DEFAULT 0, motion TEXT);
CREATE TABLE item_reactions (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   value INTEGER NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY(user_id, item_id));
CREATE TABLE item_comments (
	   id INTEGER PRIMARY KEY, item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   user_id INTEGER REFERENCES users(id) ON DELETE SET NULL, parent_id INTEGER REFERENCES item_comments(id) ON DELETE CASCADE,
	   author TEXT NOT NULL DEFAULT '', body TEXT NOT NULL, imported INTEGER NOT NULL DEFAULT 0,
	   likes INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, edited_at INTEGER);
CREATE TABLE item_stats (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   plays INTEGER NOT NULL DEFAULT 0, seconds REAL NOT NULL DEFAULT 0, completes INTEGER NOT NULL DEFAULT 0,
	   skips INTEGER NOT NULL DEFAULT 0, last_at INTEGER NOT NULL, PRIMARY KEY(user_id, item_id));
CREATE TABLE play_log (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   day INTEGER NOT NULL, seconds REAL NOT NULL, PRIMARY KEY(user_id, item_id, day));
CREATE TABLE share_links (
	   id INTEGER PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   kind TEXT NOT NULL, target_id INTEGER NOT NULL, title TEXT NOT NULL,
	   allow_download INTEGER NOT NULL DEFAULT 0, expires_at INTEGER, views INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
CREATE TABLE creators (
	   id INTEGER PRIMARY KEY, library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
	   key TEXT NOT NULL, name TEXT NOT NULL, handle TEXT NOT NULL DEFAULT '', description TEXT NOT NULL DEFAULT '',
	   avatar TEXT NOT NULL DEFAULT '', banner TEXT NOT NULL DEFAULT '', platform TEXT NOT NULL DEFAULT '', url TEXT NOT NULL DEFAULT '',
	   folder TEXT NOT NULL DEFAULT '', added_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(library_id, key));
CREATE TABLE video_meta (
	   item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
	   library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
	   creator_id INTEGER REFERENCES creators(id) ON DELETE SET NULL,
	   platform TEXT NOT NULL DEFAULT '', source_url TEXT NOT NULL DEFAULT '', upload_date TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '',
	   orig_views INTEGER NOT NULL DEFAULT 0, orig_likes INTEGER NOT NULL DEFAULT 0, vertical INTEGER NOT NULL DEFAULT 0,
	   playlist TEXT NOT NULL DEFAULT '', custom TEXT NOT NULL DEFAULT '', edited INTEGER NOT NULL DEFAULT 0);
CREATE TABLE creator_subs (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   creator_id INTEGER NOT NULL REFERENCES creators(id) ON DELETE CASCADE,
	   created_at INTEGER NOT NULL, PRIMARY KEY(user_id, creator_id));
CREATE TABLE collections (
	   id INTEGER PRIMARY KEY, owner_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', kind TEXT NOT NULL DEFAULT 'manual', rule TEXT NOT NULL DEFAULT '',
	   shared INTEGER NOT NULL DEFAULT 0, system TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE collection_items (
	   collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   added_at INTEGER NOT NULL, PRIMARY KEY(collection_id, item_id));
CREATE TABLE collection_shows (
	   collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
	   show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
	   added_at INTEGER NOT NULL, PRIMARY KEY(collection_id, show_id));
CREATE TABLE radio_meta (
	   item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
	   source TEXT NOT NULL DEFAULT '', source_id TEXT NOT NULL DEFAULT '',
	   homepage TEXT NOT NULL DEFAULT '', country TEXT NOT NULL DEFAULT '', country_code TEXT NOT NULL DEFAULT '',
	   language TEXT NOT NULL DEFAULT '', codec TEXT NOT NULL DEFAULT '', bitrate INTEGER NOT NULL DEFAULT 0, hls INTEGER NOT NULL DEFAULT 0,
	   dir_ok INTEGER NOT NULL DEFAULT -1, dir_gone INTEGER NOT NULL DEFAULT 0, dir_checked INTEGER NOT NULL DEFAULT 0,
	   fail_count INTEGER NOT NULL DEFAULT 0, last_ok INTEGER NOT NULL DEFAULT 0, last_check INTEGER NOT NULL DEFAULT 0, last_error TEXT NOT NULL DEFAULT '');
CREATE TABLE game_core_audit (
	   id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, user_name TEXT NOT NULL DEFAULT '', action TEXT NOT NULL,
	   core TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '', module TEXT NOT NULL DEFAULT '');
CREATE TABLE task_history (
	   id TEXT PRIMARY KEY, type TEXT NOT NULL, title TEXT NOT NULL, state TEXT NOT NULL, phase TEXT NOT NULL DEFAULT '',
	   library_id INTEGER NOT NULL DEFAULT 0, library_name TEXT NOT NULL DEFAULT '',
	   done INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL DEFAULT 0, unit TEXT NOT NULL DEFAULT '',
	   started_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, finished_at INTEGER NOT NULL DEFAULT 0,
	   by_id INTEGER NOT NULL DEFAULT 0, by_name TEXT NOT NULL DEFAULT '', source TEXT NOT NULL DEFAULT '',
	   result TEXT NOT NULL DEFAULT '', error TEXT NOT NULL DEFAULT '', fix TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '',
	   problem_count INTEGER NOT NULL DEFAULT 0, problems TEXT NOT NULL DEFAULT '', retry_key TEXT NOT NULL DEFAULT '',
	   private INTEGER NOT NULL DEFAULT 0, admin_only INTEGER NOT NULL DEFAULT 0);
CREATE TABLE metrics_hourly (
	   hour INTEGER NOT NULL, name TEXT NOT NULL, avg REAL NOT NULL, peak REAL NOT NULL, PRIMARY KEY(hour, name));
CREATE TABLE stream_bytes (
	   day INTEGER NOT NULL, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, bytes INTEGER NOT NULL,
	   PRIMARY KEY(day, user_id));
CREATE TABLE screen_time (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, day INTEGER NOT NULL,
	   seconds INTEGER NOT NULL DEFAULT 0, extra_seconds INTEGER NOT NULL DEFAULT 0, extra_until INTEGER NOT NULL DEFAULT 0,
	   PRIMARY KEY(user_id, day));
CREATE TABLE profile_watch (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, day INTEGER NOT NULL, item_id INTEGER NOT NULL,
	   seconds REAL NOT NULL DEFAULT 0, title TEXT NOT NULL DEFAULT '', kind TEXT NOT NULL DEFAULT '', last_at INTEGER NOT NULL DEFAULT 0,
	   PRIMARY KEY(user_id, day, item_id));
CREATE TABLE profile_events (
	   id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, at INTEGER NOT NULL,
	   kind TEXT NOT NULL, item_id INTEGER NOT NULL DEFAULT 0, title TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '');
CREATE TABLE p2p_devices (
	   id TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   name TEXT NOT NULL DEFAULT '', platform TEXT NOT NULL DEFAULT '', how TEXT NOT NULL DEFAULT '',
	   created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL DEFAULT 0, last_path TEXT NOT NULL DEFAULT '');
CREATE TABLE saved_files (
	   path TEXT PRIMARY KEY, written_at INTEGER NOT NULL, size INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE share_link_items (
	   share_id INTEGER NOT NULL REFERENCES share_links(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   PRIMARY KEY(share_id, item_id));
CREATE TABLE item_files (
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE, n INTEGER NOT NULL, path TEXT NOT NULL,
	   PRIMARY KEY(item_id, n)) WITHOUT ROWID;
CREATE TABLE item_edits (
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE, field TEXT NOT NULL,
	   PRIMARY KEY(item_id, field)) WITHOUT ROWID;
CREATE TABLE library_scans (
	   library_id INTEGER PRIMARY KEY REFERENCES libraries(id) ON DELETE CASCADE,
	   mode TEXT NOT NULL, started_at INTEGER NOT NULL, queued INTEGER NOT NULL DEFAULT 0);
CREATE TABLE scan_describe (
	   item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
	   library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE);
CREATE TABLE channels (
	   id INTEGER PRIMARY KEY, number TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
	   enabled INTEGER NOT NULL DEFAULT 1, definition TEXT NOT NULL, seed INTEGER NOT NULL,
	   rev INTEGER NOT NULL DEFAULT 1, anchor_day INTEGER NOT NULL, logo TEXT NOT NULL DEFAULT '',
	   visibility TEXT NOT NULL DEFAULT '', count_progress INTEGER NOT NULL DEFAULT 0,
	   created_by INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, categories TEXT NOT NULL DEFAULT '', look TEXT NOT NULL DEFAULT '');
CREATE TABLE channel_days (
	   channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
	   day INTEGER NOT NULL, rev INTEGER NOT NULL, programmes TEXT NOT NULL, state TEXT NOT NULL,
	   PRIMARY KEY(channel_id, day));
CREATE TABLE channel_history (
	   id INTEGER PRIMARY KEY, channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
	   saved_at INTEGER NOT NULL, name TEXT NOT NULL, definition TEXT NOT NULL);
CREATE TABLE epg_programmes (
	   channel TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER NOT NULL, title TEXT NOT NULL,
	   sub TEXT NOT NULL DEFAULT '', descr TEXT NOT NULL DEFAULT '', category TEXT NOT NULL DEFAULT '',
	   rating TEXT NOT NULL DEFAULT '', season INTEGER, episode INTEGER, source TEXT NOT NULL DEFAULT '', extra TEXT NOT NULL DEFAULT '',
	   PRIMARY KEY(channel, start));
CREATE TABLE recordings (
	   id INTEGER PRIMARY KEY, channel_id INTEGER NOT NULL, user_id INTEGER, title TEXT NOT NULL, sub TEXT NOT NULL DEFAULT '',
	   start INTEGER NOT NULL, stop INTEGER NOT NULL, status TEXT NOT NULL, path TEXT NOT NULL DEFAULT '',
	   error TEXT NOT NULL DEFAULT '', rule_id INTEGER, created_at INTEGER NOT NULL, pad_before INTEGER NOT NULL DEFAULT 0, pad_after INTEGER NOT NULL DEFAULT 0, season INTEGER, episode INTEGER);
CREATE TABLE recording_rules (
	   id INTEGER PRIMARY KEY, channel_id INTEGER NOT NULL, user_id INTEGER, title TEXT NOT NULL, created_at INTEGER NOT NULL, any_channel INTEGER NOT NULL DEFAULT 0, new_only INTEGER NOT NULL DEFAULT 0, keep INTEGER NOT NULL DEFAULT 0, pad_before INTEGER NOT NULL DEFAULT 0, pad_after INTEGER NOT NULL DEFAULT 0);
CREATE TABLE channel_bumpers (
	   item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
	   name TEXT NOT NULL DEFAULT '', uploaded INTEGER NOT NULL DEFAULT 0, added_at INTEGER NOT NULL);
CREATE TABLE tv_favourites (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   channel TEXT NOT NULL, added_at INTEGER NOT NULL, PRIMARY KEY(user_id, channel));
CREATE TABLE tv_reminders (
	   id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   channel TEXT NOT NULL, title TEXT NOT NULL, sub TEXT NOT NULL DEFAULT '', start INTEGER NOT NULL, stop INTEGER NOT NULL,
	   UNIQUE(user_id, channel, start));
CREATE TABLE tv_sets (
	   id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   name TEXT NOT NULL, shared INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE tv_set_channels (
	   set_id INTEGER NOT NULL REFERENCES tv_sets(id) ON DELETE CASCADE,
	   channel TEXT NOT NULL, position INTEGER NOT NULL, PRIMARY KEY(set_id, channel));
CREATE TABLE tv_set_order (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   set_id INTEGER NOT NULL REFERENCES tv_sets(id) ON DELETE CASCADE,
	   position INTEGER NOT NULL, PRIMARY KEY(user_id, set_id));
CREATE TABLE "epg_channels" (source_id INTEGER NOT NULL, epg_id TEXT NOT NULL, name TEXT NOT NULL, PRIMARY KEY(source_id, epg_id));
CREATE TABLE title_meta (
	   target TEXT NOT NULL, target_id INTEGER NOT NULL,
	   locks TEXT NOT NULL DEFAULT '', sources TEXT NOT NULL DEFAULT '{}', baseline TEXT NOT NULL DEFAULT '{}',
	   match_state TEXT NOT NULL DEFAULT '', suggestions TEXT NOT NULL DEFAULT '', suggested_at INTEGER NOT NULL DEFAULT 0,
	   director TEXT NOT NULL DEFAULT '', edition TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '',
	   banner TEXT NOT NULL DEFAULT '', logo TEXT NOT NULL DEFAULT '', audio_format TEXT NOT NULL DEFAULT '',
	   PRIMARY KEY(target, target_id)) WITHOUT ROWID;
CREATE TABLE meta_history (
	   id INTEGER PRIMARY KEY, batch TEXT NOT NULL, at INTEGER NOT NULL, user_name TEXT NOT NULL DEFAULT '', action TEXT NOT NULL,
	   target TEXT NOT NULL, target_id INTEGER NOT NULL, title TEXT NOT NULL DEFAULT '', before_json TEXT NOT NULL, undone INTEGER NOT NULL DEFAULT 0);
CREATE TABLE title_brands (
	   kind TEXT NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL, library_id INTEGER NOT NULL,
	   item_id INTEGER REFERENCES items(id) ON DELETE CASCADE,
	   show_id INTEGER REFERENCES shows(id) ON DELETE CASCADE);
CREATE TABLE logos (
	   id INTEGER PRIMARY KEY, kind TEXT NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL,
	   status TEXT NOT NULL DEFAULT 'pending', source TEXT NOT NULL DEFAULT '', source_id TEXT NOT NULL DEFAULT '',
	   source_url TEXT NOT NULL DEFAULT '', license TEXT NOT NULL DEFAULT '', license_url TEXT NOT NULL DEFAULT '',
	   credit TEXT NOT NULL DEFAULT '', file TEXT NOT NULL DEFAULT '', opaque INTEGER NOT NULL DEFAULT 0,
	   version INTEGER NOT NULL DEFAULT 0, tried_at INTEGER NOT NULL DEFAULT 0,
	   UNIQUE(kind, key));
CREATE TABLE item_links (
	   item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
	   link TEXT NOT NULL, extra_type TEXT NOT NULL DEFAULT '',
	   parent_item INTEGER REFERENCES items(id) ON DELETE CASCADE,
	   parent_show INTEGER REFERENCES shows(id) ON DELETE CASCADE,
	   label TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
CREATE TABLE library_moves (
	   path TEXT PRIMARY KEY, from_library INTEGER NOT NULL, to_library INTEGER NOT NULL,
	   title TEXT NOT NULL DEFAULT '', moved_at INTEGER NOT NULL);
CREATE TABLE categories (
	   library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE, key TEXT NOT NULL,
	   name TEXT NOT NULL DEFAULT '', hidden INTEGER NOT NULL DEFAULT 0, position INTEGER NOT NULL DEFAULT 0,
	   merged_into TEXT NOT NULL DEFAULT '', art_item INTEGER NOT NULL DEFAULT 0,
	   PRIMARY KEY(library_id, key)) WITHOUT ROWID;
CREATE TABLE saved_views (
	   id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   library_id INTEGER NOT NULL DEFAULT 0, name TEXT NOT NULL, query TEXT NOT NULL,
	   pinned INTEGER NOT NULL DEFAULT 0, position INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
CREATE TABLE match_rules (
	   id INTEGER PRIMARY KEY, library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
	   position INTEGER NOT NULL DEFAULT 0, pattern TEXT NOT NULL, lookup TEXT NOT NULL DEFAULT 'auto',
	   tags TEXT NOT NULL DEFAULT '', extra TEXT NOT NULL DEFAULT '', enabled INTEGER NOT NULL DEFAULT 1);
CREATE TABLE listing_titles (
	   target TEXT NOT NULL, target_id INTEGER NOT NULL, region TEXT NOT NULL, checked_at INTEGER NOT NULL,
	   tmdb_kind TEXT NOT NULL DEFAULT '', tmdb_id TEXT NOT NULL DEFAULT '',
	   PRIMARY KEY(target, target_id, region)) WITHOUT ROWID;
CREATE TABLE listings (
	   target TEXT NOT NULL, target_id INTEGER NOT NULL, region TEXT NOT NULL, platform_key TEXT NOT NULL,
	   platform TEXT NOT NULL, offer TEXT NOT NULL,
	   PRIMARY KEY(target, target_id, region, platform_key)) WITHOUT ROWID;
CREATE TABLE watch_offers_cache (
	   source TEXT NOT NULL, kind TEXT NOT NULL, tmdb_id TEXT NOT NULL, region TEXT NOT NULL,
	   fetched_at INTEGER NOT NULL, body TEXT NOT NULL,
	   PRIMARY KEY(source, kind, tmdb_id, region)) WITHOUT ROWID;
CREATE TABLE media_markers (
	   item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
	   scanned TEXT NOT NULL DEFAULT '', manual TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL DEFAULT 0, detected TEXT NOT NULL DEFAULT '');
CREATE TABLE people (
	   id INTEGER PRIMARY KEY, name TEXT NOT NULL, sort_name TEXT NOT NULL, key TEXT NOT NULL,
	   photo TEXT NOT NULL DEFAULT '', birthday TEXT NOT NULL DEFAULT '', deathday TEXT NOT NULL DEFAULT '',
	   birthplace TEXT NOT NULL DEFAULT '', biography TEXT NOT NULL DEFAULT '', known_for TEXT NOT NULL DEFAULT '',
	   tmdb_id TEXT NOT NULL DEFAULT '', imdb_id TEXT NOT NULL DEFAULT '', tvdb_id TEXT NOT NULL DEFAULT '', tvmaze_id TEXT NOT NULL DEFAULT '',
	   details_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE credits (
	   person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
	   target TEXT NOT NULL, target_id INTEGER NOT NULL, source TEXT NOT NULL,
	   role TEXT NOT NULL, department TEXT NOT NULL DEFAULT '', job TEXT NOT NULL DEFAULT '',
	   character TEXT NOT NULL DEFAULT '', ord INTEGER NOT NULL DEFAULT 0);
CREATE TABLE credits_read (
	   target TEXT NOT NULL, target_id INTEGER NOT NULL, source TEXT NOT NULL, at INTEGER NOT NULL DEFAULT 0,
	   PRIMARY KEY(target, target_id, source)) WITHOUT ROWID;
CREATE TABLE lyrics_offsets (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   offset_ms INTEGER NOT NULL, PRIMARY KEY(user_id, item_id));
CREATE TABLE music_recording_ids (
	   item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
	   isrc TEXT NOT NULL DEFAULT '', recording TEXT NOT NULL DEFAULT '');
CREATE TABLE music_video_links (
	   song_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   video_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   state TEXT NOT NULL,  -- tied | suggested | untied
	   how TEXT NOT NULL,    -- isrc | recording | name | close | hand
	   sync_ms INTEGER, by TEXT NOT NULL DEFAULT '',
	   created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
	   PRIMARY KEY(song_id, video_id));
CREATE TABLE ltc_rules (
	   library_id INTEGER PRIMARY KEY REFERENCES libraries(id) ON DELETE CASCADE,
	   policy TEXT NOT NULL, output TEXT NOT NULL DEFAULT 'keep',
	   allow_writes INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL, auto INTEGER NOT NULL DEFAULT 0, auto_since INTEGER NOT NULL DEFAULT 0);
CREATE TABLE ltc_runs (
	   id INTEGER PRIMARY KEY, library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
	   dry INTEGER NOT NULL DEFAULT 0, policy TEXT NOT NULL, output TEXT NOT NULL, state TEXT NOT NULL,
	   by_id INTEGER, by_name TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, finished_at INTEGER,
	   summary TEXT NOT NULL DEFAULT '{}', auto INTEGER NOT NULL DEFAULT 0);
CREATE TABLE ltc_files (
	   id INTEGER PRIMARY KEY, run_id INTEGER NOT NULL REFERENCES ltc_runs(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL, part INTEGER NOT NULL DEFAULT 0, path TEXT NOT NULL,
	   verdict TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', plan TEXT NOT NULL DEFAULT '{}',
	   state TEXT NOT NULL, message TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '',
	   size_before INTEGER NOT NULL DEFAULT 0, mtime_before INTEGER NOT NULL DEFAULT 0, size_after INTEGER NOT NULL DEFAULT 0,
	   est_bytes INTEGER NOT NULL DEFAULT 0, est_sec REAL NOT NULL DEFAULT 0, duration REAL NOT NULL DEFAULT 0,
	   temp_path TEXT NOT NULL DEFAULT '', final_path TEXT NOT NULL DEFAULT '', kept_path TEXT NOT NULL DEFAULT '',
	   swap TEXT NOT NULL DEFAULT '', finished_at INTEGER, sidecars TEXT NOT NULL DEFAULT '{}');
CREATE TABLE ltc_memo (
	   path TEXT NOT NULL, policy TEXT NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL,
	   outcome TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(path, policy));
CREATE INDEX items_album ON items(library_id, album_artist, album);
CREATE INDEX annotations_user_item ON annotations(user_id, item_id);
CREATE INDEX photo_time ON photo_meta(library_id, taken_at DESC, item_id DESC);
CREATE INDEX photo_ym ON photo_meta(library_id, ym);
CREATE INDEX photo_geo ON photo_meta(library_id, lat, lon) WHERE lat IS NOT NULL;
CREATE INDEX item_reactions_item ON item_reactions(item_id, value);
CREATE INDEX item_comments_item ON item_comments(item_id, created_at);
CREATE INDEX item_stats_item ON item_stats(item_id);
CREATE INDEX item_stats_user ON item_stats(user_id, last_at DESC);
CREATE INDEX play_log_user_day ON play_log(user_id, day);
CREATE INDEX share_links_user ON share_links(user_id, created_at DESC);
CREATE INDEX video_meta_lib ON video_meta(library_id, upload_date DESC);
CREATE INDEX video_meta_creator ON video_meta(creator_id, upload_date DESC);
CREATE INDEX collections_owner ON collections(owner_id, name);
CREATE INDEX items_lib_title ON items(library_id, sort_title COLLATE NOCASE);
CREATE INDEX items_lib_added ON items(library_id, added_at);
CREATE INDEX items_lib_missing ON items(library_id, missing);
CREATE INDEX items_added ON items(added_at);
CREATE INDEX items_show_totals ON items(show_id, missing, season, added_at);
CREATE INDEX progress_item ON progress(item_id);
CREATE INDEX progress_recent ON progress(user_id, watched, updated_at);
CREATE INDEX annotations_item ON annotations(item_id);
CREATE INDEX radio_meta_source ON radio_meta(source, dir_checked);
CREATE INDEX items_cd_disc ON items(cd_disc) WHERE cd_disc IS NOT NULL;
CREATE INDEX task_history_finished ON task_history(finished_at);
CREATE INDEX share_links_target ON share_links(kind, target_id);
CREATE INDEX profile_events_user ON profile_events(user_id, id DESC);
CREATE INDEX p2p_devices_user ON p2p_devices(user_id);
CREATE INDEX share_link_items_item ON share_link_items(item_id);
CREATE INDEX item_files_path ON item_files(path);
CREATE INDEX scan_describe_library ON scan_describe(library_id);
CREATE INDEX channel_history_ch ON channel_history(channel_id, id);
CREATE INDEX epg_programmes_stop ON epg_programmes(stop);
CREATE INDEX recordings_start ON recordings(status, start);
CREATE INDEX tv_reminders_user ON tv_reminders(user_id, start);
CREATE INDEX tv_sets_user ON tv_sets(user_id);
CREATE INDEX epg_programmes_title ON epg_programmes(title COLLATE NOCASE, start);
CREATE INDEX meta_history_batch ON meta_history(batch);
CREATE INDEX title_brands_key ON title_brands(kind, key);
CREATE INDEX title_brands_lib ON title_brands(library_id, kind);
CREATE INDEX title_brands_item ON title_brands(item_id) WHERE item_id IS NOT NULL;
CREATE INDEX title_brands_show ON title_brands(show_id) WHERE show_id IS NOT NULL;
CREATE INDEX item_links_parent ON item_links(parent_item) WHERE parent_item IS NOT NULL;
CREATE INDEX item_links_show ON item_links(parent_show) WHERE parent_show IS NOT NULL;
CREATE INDEX library_moves_from ON library_moves(from_library);
CREATE INDEX library_moves_to ON library_moves(to_library);
CREATE INDEX saved_views_user ON saved_views(user_id, position);
CREATE INDEX match_rules_lib ON match_rules(library_id, position);
CREATE INDEX listings_platform ON listings(region, platform_key);
CREATE INDEX people_key ON people(key);
CREATE INDEX people_sort ON people(sort_name COLLATE NOCASE);
CREATE INDEX people_tmdb ON people(tmdb_id) WHERE tmdb_id <> '';
CREATE INDEX people_imdb ON people(imdb_id) WHERE imdb_id <> '';
CREATE INDEX people_tvdb ON people(tvdb_id) WHERE tvdb_id <> '';
CREATE INDEX people_tvmaze ON people(tvmaze_id) WHERE tvmaze_id <> '';
CREATE INDEX credits_target ON credits(target, target_id, source);
CREATE INDEX credits_person ON credits(person_id, target, target_id);
CREATE INDEX music_video_links_video ON music_video_links(video_id, state);
CREATE INDEX ltc_runs_library ON ltc_runs(library_id, id);
CREATE INDEX ltc_files_run ON ltc_files(run_id, id);
CREATE INDEX ltc_files_item ON ltc_files(item_id);
CREATE INDEX ltc_files_swap ON ltc_files(swap) WHERE swap <> '';
CREATE TRIGGER share_links_item_gone AFTER DELETE ON items BEGIN
	   DELETE FROM share_links WHERE kind = 'item' AND target_id = OLD.id;
	 END;
CREATE TRIGGER profile_watch_new AFTER INSERT ON play_log WHEN EXISTS (SELECT 1 FROM users u WHERE u.id = NEW.user_id AND u.is_admin = 0 AND (u.kind <> 'adult' OR IFNULL(u.restrictions, '') <> '')) BEGIN
	   INSERT INTO profile_watch(user_id, day, item_id, title, kind)
	     SELECT NEW.user_id, NEW.day, NEW.item_id, IFNULL((SELECT title FROM items WHERE id = NEW.item_id), ''), IFNULL((SELECT kind FROM items WHERE id = NEW.item_id), '')
	     WHERE NOT EXISTS (SELECT 1 FROM profile_watch WHERE user_id = NEW.user_id AND day = NEW.day AND item_id = NEW.item_id);
	   UPDATE profile_watch SET seconds = seconds + NEW.seconds, last_at = CAST(strftime('%s', 'now') AS INTEGER)
	     WHERE user_id = NEW.user_id AND day = NEW.day AND item_id = NEW.item_id;
	 END;
CREATE TRIGGER profile_watch_more AFTER UPDATE OF seconds ON play_log WHEN NEW.seconds > OLD.seconds AND EXISTS (SELECT 1 FROM users u WHERE u.id = NEW.user_id AND u.is_admin = 0 AND (u.kind <> 'adult' OR IFNULL(u.restrictions, '') <> '')) BEGIN
	   INSERT INTO profile_watch(user_id, day, item_id, title, kind)
	     SELECT NEW.user_id, NEW.day, NEW.item_id, IFNULL((SELECT title FROM items WHERE id = NEW.item_id), ''), IFNULL((SELECT kind FROM items WHERE id = NEW.item_id), '')
	     WHERE NOT EXISTS (SELECT 1 FROM profile_watch WHERE user_id = NEW.user_id AND day = NEW.day AND item_id = NEW.item_id);
	   UPDATE profile_watch SET seconds = seconds + NEW.seconds - OLD.seconds, last_at = CAST(strftime('%s', 'now') AS INTEGER)
	     WHERE user_id = NEW.user_id AND day = NEW.day AND item_id = NEW.item_id;
	 END;
CREATE TRIGGER title_meta_item_gone AFTER DELETE ON items BEGIN
	   DELETE FROM title_meta WHERE target = 'item' AND target_id = OLD.id; END;
CREATE TRIGGER title_meta_show_gone AFTER DELETE ON shows BEGIN
	   DELETE FROM title_meta WHERE target = 'show' AND target_id = OLD.id; END;
CREATE TRIGGER listings_item_gone AFTER DELETE ON items BEGIN
	   DELETE FROM listings WHERE target = 'item' AND target_id = OLD.id;
	   DELETE FROM listing_titles WHERE target = 'item' AND target_id = OLD.id; END;
CREATE TRIGGER listings_show_gone AFTER DELETE ON shows BEGIN
	   DELETE FROM listings WHERE target = 'show' AND target_id = OLD.id;
	   DELETE FROM listing_titles WHERE target = 'show' AND target_id = OLD.id; END;
CREATE TRIGGER credits_item_gone AFTER DELETE ON items BEGIN
	   DELETE FROM credits WHERE target = 'item' AND target_id = OLD.id; END;
CREATE TRIGGER credits_show_gone AFTER DELETE ON shows BEGIN
	   DELETE FROM credits WHERE target = 'show' AND target_id = OLD.id; END;

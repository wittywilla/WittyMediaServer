-- The tables that are read, as release 0.9.5 itself made them in a new data folder. Made-up data only.
PRAGMA foreign_keys = OFF;
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE "users" (
	   id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE NOT NULL, password_hash TEXT NOT NULL,
	   is_admin INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, kind TEXT NOT NULL DEFAULT 'adult', restrictions TEXT, ui TEXT, password_weak INTEGER, totp_secret TEXT, totp_on INTEGER NOT NULL DEFAULT 0, totp_last INTEGER NOT NULL DEFAULT 0, recovery_codes TEXT, display_name TEXT NOT NULL DEFAULT '', show_username INTEGER NOT NULL DEFAULT 0, avatar TEXT NOT NULL DEFAULT '');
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
CREATE TABLE progress (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   position_sec REAL NOT NULL, duration_sec REAL NOT NULL, watched INTEGER NOT NULL DEFAULT 0,
	   disc_title INTEGER, updated_at INTEGER NOT NULL, PRIMARY KEY(user_id, item_id));
CREATE TABLE item_reactions (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
	   value INTEGER NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY(user_id, item_id));
CREATE TABLE item_edits (
	   item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE, field TEXT NOT NULL,
	   PRIMARY KEY(item_id, field)) WITHOUT ROWID;
CREATE TABLE title_meta (
	   target TEXT NOT NULL, target_id INTEGER NOT NULL,
	   locks TEXT NOT NULL DEFAULT '', sources TEXT NOT NULL DEFAULT '{}', baseline TEXT NOT NULL DEFAULT '{}',
	   match_state TEXT NOT NULL DEFAULT '', suggestions TEXT NOT NULL DEFAULT '', suggested_at INTEGER NOT NULL DEFAULT 0,
	   director TEXT NOT NULL DEFAULT '', edition TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '',
	   banner TEXT NOT NULL DEFAULT '', logo TEXT NOT NULL DEFAULT '', audio_format TEXT NOT NULL DEFAULT '',
	   PRIMARY KEY(target, target_id)) WITHOUT ROWID;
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

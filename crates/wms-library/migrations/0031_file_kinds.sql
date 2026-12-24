-- What the server's FFmpeg reads: the endings its readers name, kept while the build is the same.
CREATE TABLE ffmpeg_endings (
    build  TEXT PRIMARY KEY,
    answer TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- What was found in a file whose name doesn't say, for as long as the file is the same size and time.
CREATE TABLE odd_files (
    path     TEXT PRIMARY KEY,
    size     INTEGER NOT NULL,
    modified INTEGER NOT NULL,
    video    INTEGER NOT NULL,
    sound    INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

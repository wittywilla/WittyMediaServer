-- The libraries modules made, and who holds each: only that module fills, renames or removes it. A library outlives its
-- module when the module is removed but its data is kept, so it can carry on when it's installed again.
CREATE TABLE module_libraries (
  library INTEGER PRIMARY KEY REFERENCES libraries (id) ON DELETE CASCADE,
  module  TEXT NOT NULL
) STRICT;
CREATE INDEX module_libraries_module ON module_libraries (module);

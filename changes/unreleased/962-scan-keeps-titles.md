Fixed
- **A scan no longer renames games back to their file names.** Every scan after the first gave each game the name
  its file has again ("µCity" became "ucity"), dropping the name, tagline and year its module had found for it,
  until a full scan put them back. A scan now leaves those as they are for a file that hasn't changed; a new or
  changed file, and every file in a full scan, is still named and looked up afresh. This is for libraries a module
  scans and describes, such as games.

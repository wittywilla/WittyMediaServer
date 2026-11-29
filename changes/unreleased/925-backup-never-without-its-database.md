Fixed
- **A backup is never made without its database** (#925). If the copy of the database couldn't be read, the backup
  was made anyway with a note among its problems, and a scheduled one then removed the older, whole ones. It now
  fails. A restore that has to move files to another drive no longer depends on Windows being set to English, and
  a restore can't be taken back while its backup is still being unpacked.

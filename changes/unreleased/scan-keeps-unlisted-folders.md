Fixed
- **A scan keeps what it couldn't look at.** A folder inside a library that couldn't be listed once a scan was
  under way (a share that dropped, a change of permissions) had everything in it marked missing, as if deleted.
  Those folders now keep their titles, as a drive that is away does. Search also notices titles going missing and
  coming back (it could keep or lack one until something else in the library changed), and on Windows a library
  rule's "extra" is attached to the only film in its folder, which never happened.

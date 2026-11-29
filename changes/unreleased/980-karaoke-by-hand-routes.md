Removed
- **Karaoke's by-hand routes.** `POST /media/{id}/stems/approximate` and `…/stems/separate`, the `separation` part of
  `GET /media/{id}/stems`, and the feature names `stems-approximate` and `stems-separate` are gone: opening karaoke
  (`POST /media/{id}/karaoke/prepare`) is the one way a karaoke version is made, as every app already does. Settings
  and Repair say "quick version", as the player does (#980).

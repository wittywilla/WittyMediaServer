Fixed
- **Undoing a restore can no longer lose what the restore replaced** (#867). After the data folder had moved, Undo
  put nothing back, said it had, and deleted the copy of what was there before. A restore cut off by a power cut
  at the wrong moment did the same at the next start. Undo now follows a data folder that has moved, a restore
  cut off is put back by what is on the disk, and a safety copy that still holds anything is never deleted.

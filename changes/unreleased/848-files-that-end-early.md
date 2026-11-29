Fixed
- **Files that end early** (#848). A download or copy that was cut off still gives its whole length in its header,
  so a channel scheduled all of it, and joining it past where its picture really ends made a broken segment that
  players failed on before the channel's card came. The scan now reads where the picture ends and keeps that as the
  length, WittyTV checks the same for files scanned before, and **Library health** lists them as **Files that end
  early**.

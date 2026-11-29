Changed
- **Karaoke's separated version in seconds, not minutes.** With Demucs on a graphics card, a song's first separated
  version took 78 to 164 s to be heard on a busy server, of which the card's own work was 8 s: Python and the model
  were started again for every song, at low priority, and the four parts were converted one at a time. Demucs now
  stays running between songs (and leaves after ten minutes idle), the parts are converted side by side, and the
  next song in the queue is made ahead: 34 s for the first song of a sitting, 12 s for the next (#970).

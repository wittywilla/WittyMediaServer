Fixed
- **Karaoke takes the voice out at once.** The first karaoke of a song left the voice in for most of a minute on a busy
  server (50 to 68 s measured), and about 3 s every time after, while the server made a quick version. The browser now
  makes it as the song plays: the voice drops as karaoke opens, and the song never stops or loses its place. The
  separated version takes over with a short fade when it's ready. A mono recording says there's nothing to take out.
  The first key after the player's controls fade is no longer lost (#950).

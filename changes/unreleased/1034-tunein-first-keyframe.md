Fixed
- **Channels start with picture and sound together.** A tuner joins a broadcast part way through, with the
  sound sent ahead of the picture, and the converted stream showed the first picture standing still for one
  to three seconds while the sound played. A channel now starts at its first complete picture, with the
  sound from the same moment. On small servers a channel also waits for two segments before it plays, as a
  tuner sends at viewing speed and the player otherwise ran out of picture at once (#1034).

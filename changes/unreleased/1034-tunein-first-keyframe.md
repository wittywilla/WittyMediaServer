Fixed
- **Channels start with picture and sound together.** A tuner joins a broadcast part way through, with the
  sound sent ahead of the picture, and the converted stream showed the first picture standing still for one
  to three seconds while the sound played. A channel now starts at its first complete picture, with the
  sound from the same moment. On small servers a channel also waits for two segments before it plays, as a
  tuner sends at viewing speed and the player otherwise ran out of picture at once (#1034).
- **Commercial breaks keep the sound in step.** When the sound changed layout at a break (5.1 in the
  programme, stereo in the advert), the sound's times started again from nothing: for seconds after the
  break it was jumbled and out of step with the picture. A tuner's sound now keeps its own times (#1034).

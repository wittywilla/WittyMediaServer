Added
- **`wittymediaserver hardware --test` checks playback on your own hardware.** It plays a film and a channel
  through the server with each graphics encoder that works and with the processor, and says how long each
  took to start, whether picture and sound start together, whether the picture stands still at the start, and
  how long a segment takes to write to the transcode folder. The Docker guides say how to read it, and how to
  put the transcode folder on an SSD or in memory when the disk is slow (#1043).

Fixed
- **WittyTV plays over a home connection's upload.** Live TV reached peer to peer from away (as the apps do) came at
  the channel's full rate, 6 to 7 Mbit/s for a 1080p channel on a small server, above a 5 Mbit/s home upload: on the
  owner's path it stalled 11 s a minute and the player abandoned segments half loaded. Live TV's Auto quality now
  starts a device reached peer to peer at 720p and 3 Mbit/s, steps down when the stream needs more than the link gives
  or keeps stalling, up again once there's room, and remembers the step on the device. A copied channel over the cap
  is converted to it. Measured at 5 Mbit/s and 50 ms through the connector: no stalls in 76 s (was 11 s in 60 s).
  The remote smoke test checks it through a 5 Mbit/s upload and WittyRelay.

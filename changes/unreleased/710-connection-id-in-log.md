Changed
- **The connection ID is in the log at start, with its data folder.** A server started on another data folder (a
  portable copy, a test server, a new data location) has another connection ID under the same name, and devices
  paired with one can't reach the other; the line "peer-to-peer connections are on" now says which ID and folder.
  Invites and Connect a device codes carry `idEnding`, the ID's last 8 characters (#710).

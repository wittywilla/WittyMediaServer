Changed
- **Apps 0.7.0 or newer.** The app contract is reset for 0.9: `apiRevision` is 20, the baseline every 0.9 server
  has, and `features` lists only the optional parts (discs, games, live TV, karaoke and intros, peer to peer, remote
  control, watch parties). Apps older than 0.7.0 say "This server needs a newer version of the app". `GET
  /api/remote` no longer sends `state` (read `level`), and a new server name sent without its colouring is refused
  instead of being re-split. A server set up from 0.9 signs devices in with a PIN from the start; servers set up
  before keep their choice.

Fixed
- **HDR programmes on a channel are no longer washed out.** A live channel converted an HDR10 or HLG film to an
  ordinary picture without mapping its colours, as the film player does. Now the graphics chip maps them wherever
  it can, and a larger machine's processor does otherwise. A small server with no graphics chip still sends them
  as they are, because its processor can't map them in time (measured on 2 CPUs: 0.94× real time at 1080p), and
  the player's stream information says so.

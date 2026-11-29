Changed
- **Live TV's automatic quality keeps home and away apart.** The quality step was kept once for the device, so a
  phone that settled low away from home started low at home too, and climbed back with a fresh tune-in each step (and
  the other way round). The step is now kept for each kind of link: the home network (peer to peer across it included,
  which the server now tells the player), peer to peer from away, through a relay, and away some other way. A change
  goes straight to the step that fits rather than one tune-in at a time, never to a step the server's own limit would
  answer with the same stream, and the player says "Changing the quality to suit your connection…" while it does.
  The jump back to live after a long stall, which a thin buffer always cancelled, is made.

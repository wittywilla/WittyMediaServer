Fixed
- **A code from away reaches the owner's WittyRelay, not a public relay.** A TV or phone that joined by a code knew
  the server's addresses through every relay it was on, with nothing saying which was the owner's. When an ordinary
  public relay answered first, the device stayed there, where no page can pass, and said the server could be reached
  only through a public relay. It now asks the other relays which of them carry whole connections and moves to one
  (#728). The server also tells the address book about a waiting code in 30 s tries for as long as the code waits,
  rather than four tries of 90 s, and an address book that found nobody at the start is woken at once rather than
  two minutes later: in the pairing lab a code typed just after a start was found only after 108 s, or not at all.

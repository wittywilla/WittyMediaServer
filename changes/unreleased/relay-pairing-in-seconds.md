Changed
- **Pairing from away through your own WittyRelay takes seconds, not 20.** An app with an invite waited 20 s for
  its own connection before showing the invite through the relay, though a server reached only through your own
  relay can't let it in until the invite has listed it. With a relay known, the invite now goes through it after
  3 s, while the app keeps waiting for its own connection. Measured in the network simulator: connected in 9.3 s
  (was 26.4 s).

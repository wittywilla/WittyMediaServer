Fixed
- **Commercials play when a channel is tuned to during a break.** A commercial shorter than a channel's head start
  was read all at once and ended at once, which the server took for a failed copy: the next commercial waited for a
  retry, and that commercial was converted rather than copied from then on.

Fixed
- **Four smaller faults** (#864). A channel's stream folder left by a crash or a power cut is cleared at the next
  start; it stayed for good, a time-shift buffer's worth each. Restoring a backup during first-time setup from
  another device no longer says "too many wrong setup codes" after five requests with the right one. Changing your
  password keeps you signed in on the device you changed it on, whatever else that device sends. A database being
  repaired or restored loses its rows without a parent in every table, not only most of them.

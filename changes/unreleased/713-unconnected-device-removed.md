Fixed
- **A device that never connected doesn't stay on the list.** A join that failed on the way left a device an invite
  added on the Remote access list for good, and on your WittyRelay's list too. It is still shown as invited and not
  yet connected, and now it is taken off an hour after it was added if it never made a request (#713). A device
  added while signed in at home stays, as it may not connect from away until its owner is away.

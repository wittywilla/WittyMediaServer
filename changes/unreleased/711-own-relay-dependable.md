Changed
- **Your own WittyRelay is as dependable as the rest, and stays optional.** Each relay is registered with on its own,
  so one that is down no longer holds up the others, an invite waiting for its device to be listed, or the search for
  public relays (an unanswering relay used to hold all three for up to 30 s). When a relay restarts, the server hears
  the connection drop and registers again in seconds, not at the 5-minute renewal, so devices away from home aren't
  locked out meanwhile. A busy relay is asked again when it says (`retryAfterSec`, WittyRelay 0.3.0), and a wrong
  access key is no longer sent again on every change to the device list. An invite running out no longer costs a
  registration of its own (#711).

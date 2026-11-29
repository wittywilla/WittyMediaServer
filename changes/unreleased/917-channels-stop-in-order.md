Fixed
- **Live channels stop in order at shutdown** (#917). Stopping every channel came straight back while one could
  still be asking the database what to play next; the server now waits for each, five seconds at most.

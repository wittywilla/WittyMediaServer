Fixed
- **"Not available yet" doesn't outlast a module's release by half a day.** The server looked at the module catalogue
  3 minutes after starting and then twice a day, so a server that looked just before the 0.9 modules were published
  said "Not available yet" for up to 12 hours. While a module waits for a version made for this server, or setup
  after an update waits, it now looks again after 15 minutes, then 15, 30 and 60, and every 2 hours until one is out.
  The store says when the server last looked, with **Check now** on each module that isn't available yet, and setup
  after an update looks again when it opens on a look over 5 minutes old, so Update shows without a restart.

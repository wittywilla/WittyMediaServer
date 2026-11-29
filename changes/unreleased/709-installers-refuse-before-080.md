Changed
- **The installers stop over a copy older than 0.8.0.** 0.9 can't bring data from before 0.8.0 up to date, so the
  Windows installer, the `.deb` and `.rpm`, and the Mac installer now stop before replacing anything when
  WittyMediaServer 0.7 or older is installed, and say to install 0.8.5-alpha once and start it first, with the link (#709).

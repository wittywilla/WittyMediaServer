Fixed
- **Backup keeps the tab you chose.** Settings › Backup went back to its first tab, Back up, whenever the page was
  drawn again: on a reload, or when the app drew it anew while the server was busy, which could happen just as you
  started typing a folder under Schedule. The tab is now part of the page's address (`?tab=schedule` or
  `?tab=restore`), so it stays, and a link can open it.

Fixed
- **Scheduled backups in a shared folder are pruned only by the server that made them** (#968). Two servers saving
  to one folder each removed the other's older backups. Each scheduled backup's name now carries a mark made from its
  server, and a server prunes only its own.

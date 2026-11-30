Fixed
- **Post-update setup can always be finished.** On the Modules step after updating to 0.9, Remove said it had worked
  but left a module from the store on the list, so setup could never be finished: the module manager took a module
  made for an older server, which it turns off, for one already gone. Remove now takes it off, keeping its settings,
  saved data and the libraries that need it (they wait for it). A module with no version for this server yet also has
  **Keep it off for now**: it stays turned off, everything else works, and once a version for this server is out the
  banner for administrators offers Update.

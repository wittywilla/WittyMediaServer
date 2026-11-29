Changed
- **Modules have to be made for 0.9.** The server takes module API 6 only, built with WittyModule 0.6.0 for
  0.9.0-alpha or later (`maxServer: 0.9.x`), and the server now calls itself 0.9.0-alpha. Nothing widens a module's range any more: "Made for an older server",
  its pop-up, "Install anyway" and `confirmOlder` are gone. An installed module made for an older server is turned
  off, never deleted, and says **WittyPlay needs an update**, with **Update WittyPlay**, or **isn't ready for this
  server yet**, with **Check again**, in Settings, the store and on its own pages (`needsUpdate` on its status). Every
  store card carries one `fit.kind`, sentence and `fit.action`; the kinds `needs-update`, `not-ready` and `blocked`
  are new and `older-server` is gone. The server's own parts say the 0.9 series. The kit's tokens have `--bar-space`
  and `--sub-bar` in place of `--topbar-h`.

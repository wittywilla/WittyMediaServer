Fixed
- **The Mac installer always installs to Applications.** When macOS knew another copy of the app (one left in
  Downloads, say), the installer updated that copy instead, said it had worked, and the service then failed to
  start. The apps in the package are no longer relocatable.

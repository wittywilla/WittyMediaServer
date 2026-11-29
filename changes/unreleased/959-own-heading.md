Fixed
- **A module's own view can draw the page heading.** The SDUI catalogue lists `ownHeading` on NativeView, which the
  web app already reads, so a module page such as WittyStats's no longer shows its title twice while it loads (#959).
  The web app's module host says web host API 5 again, as the server offers it (`Offers()`) and modules ask for it
  (`"web": ">=5"`); the module API it loads bundles of is 6, now named `MODULE_API`. The module guide is titled for
  module API 6.

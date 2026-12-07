Changed
Group: WittyPlay
- **The game menu's tiles line up, a game can be left without saving, and save states have names.** (#1060, wittywilla/WittyPlay#181) A tile with no
  second line (Resume, Fast forward, Screenshot, More) sat a line lower than the tile beside it; every tile now has its
  icon and title at the same height. **Quit without saving**, beside **Save and quit**, asks first and leaves without
  writing the resume state. **Save** asks for a name (the date and time to start with) and, before writing over a save,
  names the one it replaces; names are kept with the saves on the server, so every device shows them, and can be
  changed. Needs WittyPlay with named saves; the apps show them from WittyMediaClient's next version.

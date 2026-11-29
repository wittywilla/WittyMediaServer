Removed
- **Old setting names and leftovers from before 0.7 are gone.** The server no longer reads the `hwAccel` setting
  (the list of encoders in Settings → Live transcoding replaced it), setup step names from 0.8.0 to 0.8.2, old log
  area names (`dvd`, `ffmpeg`, `signin` and the rest: a log level saved under one goes back to its default), or the
  fixer for titles an earlier name parser got wrong. The Windows installer no longer clears a 0.5.2 copy, and the
  `.zip` and `.tar.gz` no longer carry the `wms` forwarder for one: uninstall 0.5.x before installing. **If `wms.json`
  says `"listen": ":9797"`** (written by `config init` before 0.7.0), delete that line, or Settings can't change the
  port (#702).

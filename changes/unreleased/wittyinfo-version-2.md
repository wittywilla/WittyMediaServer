Changed
Group: Files beside your media
- `.wittyinfo` and `.wittyaudio` files are now version 2. The server, converting a library and the `wittyinfo` program read and write only this version: a file from an older test version is refused and says so, and is not converted. In version 2 a wrong entry is set aside and listed, and the rest of the file is still used. The editor of `wittyinfo edit` is simpler: skips, chapters, details, pictures, and the manifest itself for everything else.

Security
Group: Modules
- Every module now runs in a box of its own on Linux and macOS. It reads and changes only its own files, starts only the programs it listed, and reaches only the network and devices an administrator allowed. If your system lacks part of the box, the server says what a module could still do.
- Whoever runs the computer can allow only this project's own modules: `only-official-modules = true` in the settings file, or `WITTY_ONLY_OFFICIAL_MODULES=1`.

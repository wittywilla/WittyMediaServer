# Tests of the installers

Each proves a real install, upgrade and removal on a throwaway machine, with a before and after listing that has to match. None of them touch the machine they're started from.

| Script | Where it runs | What it proves |
|---|---|---|
| `installers-linux.sh` | anywhere Docker runs Linux containers | The `.deb` and `.rpm` on Debian, Ubuntu and Fedora, with systemd running: install, upgrade, remove, purge, `--uninstall`, nothing left. CI runs it on Debian and Fedora in full builds |
| `over-older-linux.sh` | anywhere Docker runs Linux containers | The archive, `.deb` and `.rpm` installed over a server from before 0.10: it is stopped and replaced, its folder, port and files stay, one server runs |
| `over-older-docker.sh` | anywhere Docker runs Linux containers | The image started on the volume of a server from before 0.10: the same port, its files as they were |
| `installers-freebsd.sh` | Linux with KVM and QEMU | FreeBSD's `.pkg` and `install.sh` in a real FreeBSD virtual machine: rc.d service, upgrade, repair, `--uninstall`, nothing left |
| `installers-windows-sandbox.wsb` | Windows Sandbox, on a real Windows | The same as a person does it, on real Windows. Double-click it. The sandbox vanishes when it closes, and the results stay in the folder you started it from, as `results-windows.txt` |
| `installers-windows.ps1` | run by the sandbox, and by CI on GitHub's Windows machines (`msi-upgrade.yml`) | The MSI for one person and for everyone: install, upgrade, remove, with the files and the registry the same before and after. Refuses to run anywhere else |

The tests in `crates/wms-update/src/uninstall` cover the same ground on every system, with a fake registry and fake folders for each of Windows, macOS and Linux.

## Which file?

| File | For |
|---|---|
| `openbattlenet_<version>-1_amd64.deb` | Ubuntu 24.04+ and Debian 13+ (includes `openbnet-voice`, `openbnet-webview`, and `openbnet-gamelogin.exe`): `sudo apt install ./openbattlenet_*.deb` |
| `openbattlenet-<version>-1.fc<NN>.x86_64.rpm` | Fedora and Nobara (includes `openbnet-voice`, `openbnet-webview`, and `openbnet-gamelogin.exe`): `sudo dnf install ./openbattlenet-<version>-1.fc*.x86_64.rpm` |
| `openbattlenet-<version>-x86_64-linux.tar.gz` | Any other x86-64 distro with glibc 2.39+ and WebKitGTK 6.0: unpack and run `./openbattlenet` (helpers stay beside it). On Arch-based distros, building with `packaging/arch/PKGBUILD` (`just arch-install`) produces `openbattlenet-git` with `openbnet-webpane` included (using system `wpewebkit`) |
| `openbnet-gamelogin.exe` | Standalone Windows helper for auto-signing games in (already bundled inside the `.deb`, `.rpm`, and tarball) |
| `SHA256SUMS` | Checksums of every file here: `sha256sum -c --ignore-missing SHA256SUMS` |
| `openbattlenet-debuginfo-*.rpm`, `openbattlenet-debugsource-*.rpm` | Debug symbols for the RPM, only to read a crash backtrace |
| `openbattlenet-<version>-1.fc<NN>.src.rpm` | The RPM's source package, for rebuilding it (COPR, mock, `rpmbuild --rebuild`) |
| `openbattlenet-<version>-vendor.tar.xz` | Vendored Rust crates (`cargo-vendor/`) for offline RPM builds |
| Source code (zip, tar.gz) | The tagged source, added by GitHub |

`openbnet-webpane` (embedded shop and home web pages) requires a system WPE WebKit 2.54+ package and is never bundled into the app; distros or third-party repositories that package `wpewebkit` 2.54+ can include it separately (e.g. `rpmbuild --with webpane` on Fedora produces `openbattlenet-webpane`; on Arch, `PKGBUILD` includes it in `openbattlenet-git` since `wpewebkit` is in `extra`). Without it, `openbattlenet` uses its built-in home page and opens the shop in your browser.

# flathub submission

this folder holds a flathub-ready manifest for `io.github.gloriouseggroll.OpenBattlenet`.

flathub builds from a tagged source (not a local checkout) and needs vendored cargo sources.

## prep for a new release

1. update `tag`/`commit` in the manifest to the release tag
2. download the release `openbnet-gamelogin.exe` and set its `sha256` in the manifest
3. regenerate `cargo-sources.json` from that tag's `Cargo.lock`:

   ```sh
   curl -fsSL \
     https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/master/cargo/flatpak-cargo-generator.py \
     -o /tmp/flatpak-cargo-generator.py
   python3 /tmp/flatpak-cargo-generator.py Cargo.lock -o packaging/flatpak/flathub/cargo-sources.json
   ```

4. build locally:

   ```sh
   flatpak-builder --force-clean --user --install-deps-from=flathub \
     --disable-rofiles-fuse --repo=dist/flatpak-repo build-dir \
     packaging/flatpak/flathub/io.github.gloriouseggroll.OpenBattlenet.yml
   ```

5. smoke test:

   ```sh
   flatpak install --user --reinstall dist/flatpak-repo io.github.gloriouseggroll.OpenBattlenet
   flatpak run io.github.gloriouseggroll.OpenBattlenet --minimized
   ```

6. copy `io.github.gloriouseggroll.OpenBattlenet.yml` and `cargo-sources.json` to the flathub submission repo PR.

## notes

- flathub reviewers will look closely at `--filesystem=host`, `--device=all` and `--own-name=org.kde.*`; keep the justification ready (game launcher needs host game dirs/protons/controllers/tray).
- metainfo must have screenshots before flathub accepts it.
- the local/release manifest (`../io.github.gloriouseggroll.OpenBattlenet.yml`) stays as the repo-local build used by the release workflow.

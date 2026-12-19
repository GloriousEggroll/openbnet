# Vendored crates

`iced_winit` is version 0.14.1 from crates.io (MIT, (c) the authors of
[iced](https://github.com/iced-rs/iced)) with one addition, marked with
`openbnet:` in `src/lib.rs`: `on_created`, which shows a new window to the
program before anything is drawn in it. On Wayland that is the last moment to
say which window it belongs to, and by that where it opens
(`crates/openbnet/src/parent.rs`).

On an update of iced, copy the new version and add the hook again. If iced can
set the parent of a window by itself by then, remove both.

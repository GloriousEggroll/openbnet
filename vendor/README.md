# Vendored crates

`iced_winit` is version 0.14.1 from crates.io (MIT, (c) the authors of
[iced](https://github.com/iced-rs/iced)) with two changes, marked with
`openbnet:`.

The first is an addition to `src/lib.rs`: `on_created`, which shows a new window to the
program before anything is drawn in it. On Wayland that is the last moment to
say which window it belongs to, and by that where it opens
(`crates/openbnet/src/parent.rs`).

The second, in `src/clipboard.rs` and `src/lib.rs`, is that the clipboard belongs
to the display and not to the first window. In the original it is closed with
that window and opened anew for another. On Wayland, a clipboard offer that
arrives just then is dropped by libwayland together with its object id, and the
next one ends the program: "not a valid new object id, message data_offer". It
happened when the window of the first start closed.

On an update of iced, copy the new version and make both changes again. If iced
can set the parent of a window by itself by then, or keeps its clipboard, leave
out that one.

# Vendored crates

`iced_winit` is version 0.14.1 from crates.io (MIT, (c) the authors of
[iced](https://github.com/iced-rs/iced)) with three changes, marked with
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

The third, in `src/conversion.rs`, is that a new window's smallest and largest
size, and the size it is centred by, are multiplied by the program's scale
factor, as its size is. The original takes them as they are, so with openbnet's
interface size above 100 % a window could be made smaller than its view and
opened off centre.

On an update of iced, copy the new version and make the changes again. If iced
can set the parent of a window by itself by then, keeps its clipboard, or
scales those sizes, leave out that one.

`iced_tiny_skia` is version 0.14.1 from crates.io (MIT, (c) the authors of
iced), the renderer iced falls back to when there is no usable GPU driver. It
has three fixes for shadows, marked with `openbnet:`:

- A shadow is drawn only where the window is drawn anew. In the original all
  of it is drawn again over what is there, so a dialog darkened every time
  something in it was hovered. iced's commit `05535598`.
- A quad that changes has the place of its shadow drawn anew too. iced's
  commits `669ab2bf` and `c2646f67`.
- A shadow is drawn when only it, and not its quad, is in the part drawn anew.
  Otherwise it is wiped there. iced's pull request #3359, open as of 2026-12.

iced's `master` has replaced this renderer with `iced_vello_cpu`. Leave this
crate out once openbnet is on a version with that one.

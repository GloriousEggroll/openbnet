// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen, window and input method WPE WebKit believes it has.
//!
//! WebKit draws through `WPEPlatform`, whose classes a program can derive
//! its own from. These ones show nothing: the view copies each finished
//! frame to the launcher, and cursor shapes and the caret's position are
//! reported instead of acted on. The library has a "headless" display too,
//! but it keeps the damage and the cursor to itself.
//!
//! All of the helper's `unsafe` is in this module and in `main`'s adoption
//! of the shared memory.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_uint};
use std::ptr;
use std::time::{Duration, Instant};

use glib::prelude::*;
use glib::subclass::prelude::*;
use glib::translate::{Borrowed, IntoGlib, IntoGlibPtr, ToGlibPtr};
use wpe_platform::ffi;
use wpe_platform::{
    Buffer, BufferExt, BufferFormats, BufferSHM, Display, DisplayImpl, InputMethodContext,
    InputMethodContextImpl, PreeditString, Toplevel, ToplevelImpl, View, ViewExt, ViewImpl,
};

use openbnet_pane::Rect;
use openbnet_pane::shm::Writer;
use openbnet_pane::wire::Message;

use crate::send;

/// The shortest time between two frames. A little less than a 60 Hz
/// screen's, because WebKit keeps to that pace itself for scrolling and
/// animations and the two must not get in each other's way. Without a limit
/// a playing video has it draw the page hundreds of times a second.
const PACE: Duration = Duration::from_millis(14);

/// When the launcher has not looked at a frame for this long, it is
/// probably not drawing (minimised, or behind another window), and the page
/// may wait too. Well above the pace of a slow but living launcher.
const UNSEEN: Duration = Duration::from_millis(500);
/// How often it is then checked whether it looks again.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

thread_local! {
    /// The one input method context in use; there is one view.
    static INPUT: RefCell<glib::WeakRef<PaneInput>> = RefCell::default();
    static WRITER: RefCell<Option<Writer>> = const { RefCell::new(None) };
}

glib::wrapper! {
    pub struct PaneDisplay(ObjectSubclass<DisplayClass>) @extends Display;
}

glib::wrapper! {
    pub struct PaneView(ObjectSubclass<ViewClass>) @extends View;
}

glib::wrapper! {
    pub struct PaneToplevel(ObjectSubclass<ToplevelClass>) @extends Toplevel;
}

glib::wrapper! {
    pub struct PaneInput(ObjectSubclass<InputClass>) @extends InputMethodContext;
}

/// The display, which has to exist before any other part of WebKit does.
pub fn display(writer: Writer) -> PaneDisplay {
    WRITER.with(|slot| *slot.borrow_mut() = Some(writer));
    glib::Object::new()
}

/// The window the view is in.
pub fn toplevel(display: &PaneDisplay) -> PaneToplevel {
    glib::Object::builder().property("display", display).property("max-views", 1u32).build()
}

/// The web engine's name and version, for messages.
pub fn engine() -> String {
    use wpe_webkit::ffi::{
        webkit_get_major_version, webkit_get_micro_version, webkit_get_minor_version,
    };
    // SAFETY: these take nothing and return a constant.
    let (major, minor, micro) = unsafe {
        (webkit_get_major_version(), webkit_get_minor_version(), webkit_get_micro_version())
    };
    format!("WPE WebKit {major}.{minor}.{micro}")
}

/// Types `text` into the focused field, if there is one.
pub fn commit(text: &str) {
    if let Some(input) = INPUT.with(|input| input.borrow().upgrade()) {
        input.imp().set_preedit(&input, "", 0);
        input.emit_by_name::<()>("committed", &[&text]);
    }
}

pub fn preedit(text: &str, cursor: u32) {
    if let Some(input) = INPUT.with(|input| input.borrow().upgrade()) {
        input.imp().set_preedit(&input, text, cursor);
    }
}

#[derive(Default)]
pub struct DisplayClass;

#[glib::object_subclass]
impl ObjectSubclass for DisplayClass {
    const NAME: &'static str = "OpenbnetPaneDisplay";
    type Type = PaneDisplay;
    type ParentType = Display;

    fn class_init(class: &mut Self::Class) {
        let parent: &mut glib::Class<Display> = class;
        let class = parent.as_mut();
        class.connect = Some(connect);
        class.create_view = Some(create_view);
        class.create_input_method_context = Some(create_input);
        // Without a device WebKit still renders on the GPU but hands over
        // finished frames in plain shared memory, read back by the web
        // process. That is what is wanted here, and it works with every
        // driver, which mapping GPU buffers ourselves would not.
        class.get_drm_device = None;
        class.get_preferred_buffer_formats = None;
    }
}

impl ObjectImpl for DisplayClass {}

/// Never called: `class_init` replaces the functions that would. The
/// crate's versions return borrowed objects where WebKit takes ownership.
impl DisplayImpl for DisplayClass {
    fn create_view(&self) -> &View {
        unreachable!()
    }

    fn create_input_method_context(&self) -> &InputMethodContext {
        unreachable!()
    }

    fn preferred_dmabuf_formats(&self) -> Option<BufferFormats> {
        None
    }

    fn device_node(&self) -> &CStr {
        c""
    }
}

unsafe extern "C" fn connect(
    _: *mut ffi::WPEDisplay,
    _: *mut *mut glib::ffi::GError,
) -> glib::ffi::gboolean {
    true.into_glib()
}

unsafe extern "C" fn create_view(display: *mut ffi::WPEDisplay) -> *mut ffi::WPEView {
    // SAFETY: WebKit passes the live display this function is installed on,
    // and takes over the reference that is returned.
    unsafe {
        let display: Borrowed<Display> = glib::translate::from_glib_borrow(display);
        let view: PaneView = glib::Object::builder().property("display", &*display).build();
        view.upcast::<View>().into_glib_ptr()
    }
}

unsafe extern "C" fn create_input(
    _: *mut ffi::WPEDisplay,
    view: *mut ffi::WPEView,
) -> *mut ffi::WPEInputMethodContext {
    // SAFETY: as above; `view` is the live view the context is for.
    unsafe {
        let view: Borrowed<View> = glib::translate::from_glib_borrow(view);
        let input: PaneInput = glib::Object::builder().property("view", &*view).build();
        INPUT.with(|slot| *slot.borrow_mut() = input.downgrade());
        input.upcast::<InputMethodContext>().into_glib_ptr()
    }
}

#[derive(Default)]
pub struct ViewClass {
    cursor: RefCell<String>,
    /// Since when the launcher has not taken a frame.
    unseen: Cell<Option<Instant>>,
    /// When WebKit was last told to go on.
    finished: Cell<Option<Instant>>,
}

#[glib::object_subclass]
impl ObjectSubclass for ViewClass {
    const NAME: &'static str = "OpenbnetPaneView";
    type Type = PaneView;
    type ParentType = View;
}

impl ObjectImpl for ViewClass {}

impl ViewImpl for ViewClass {
    fn render_buffer(&self, buffer: Buffer, damage: &[ffi::WPERectangle]) {
        self.copy(&buffer, damage);
        let view = self.obj().clone();
        // The frame is copied, so WebKit may draw into the buffer again.
        // Telling it so is also what lets it start the next frame.
        let mut done = Some(move || {
            view.imp().finished.set(Some(Instant::now()));
            view.buffer_rendered(&buffer);
            view.buffer_released(&buffer);
        });
        let mut finish = move || {
            if let Some(done) = done.take() {
                done();
            }
        };
        if self.unseen.get().is_some_and(|since| since.elapsed() > UNSEEN) {
            let taken = || WRITER.with(|writer| writer.borrow().as_ref().is_none_or(Writer::taken));
            glib::timeout_add_local(LOOK_AGAIN, move || {
                if !taken() {
                    return glib::ControlFlow::Continue;
                }
                finish();
                glib::ControlFlow::Break
            });
            return;
        }
        let wait = self.finished.get().map_or(Duration::ZERO, |last| {
            PACE.saturating_sub(last.elapsed())
        });
        if wait.as_millis() == 0 {
            finish();
        } else {
            glib::timeout_add_local_full(wait, glib::Priority::HIGH, move || {
                finish();
                glib::ControlFlow::Break
            });
        }
    }

    fn set_cursor_from_name(&self, name: &str) {
        if self.cursor.replace(name.to_owned()) != name {
            send(&Message::Cursor { name: name.to_owned() });
        }
    }
}

impl ViewClass {
    fn copy(&self, buffer: &Buffer, damage: &[ffi::WPERectangle]) {
        let Some(shared) = buffer.downcast_ref::<BufferSHM>() else {
            // Cannot happen without a DRM device; see above.
            eprintln!("openbnet-webpane: the web engine sent a frame of an unknown kind");
            return;
        };
        let Some(pixels) = shared.data() else {
            return;
        };
        let length = |value: i32| u32::try_from(value).unwrap_or(0);
        let damage: Vec<Rect> = damage
            .iter()
            .map(|rect| {
                let (x, y) = (length(rect.x), length(rect.y));
                let right = length(rect.x.saturating_add(rect.width)).max(x);
                let bottom = length(rect.y.saturating_add(rect.height)).max(y);
                Rect { x, y, width: right - x, height: bottom - y }
            })
            .collect();
        let size = (length(buffer.width()), length(buffer.height()));
        let news = WRITER.with(|writer| {
            let mut writer = writer.borrow_mut();
            let writer = writer.as_mut()?;
            Some(writer.publish(&pixels, shared.stride() as usize, size, &damage))
        });
        if news == Some(true) {
            self.unseen.set(None);
            send(&Message::Frame);
        } else if self.unseen.get().is_none() {
            self.unseen.set(Some(Instant::now()));
        }
    }
}

#[derive(Default)]
pub struct ToplevelClass;

#[glib::object_subclass]
impl ObjectSubclass for ToplevelClass {
    const NAME: &'static str = "OpenbnetPaneToplevel";
    type Type = PaneToplevel;
    type ParentType = Toplevel;

    fn class_init(class: &mut Self::Class) {
        let parent: &mut glib::Class<Toplevel> = class;
        parent.as_mut().get_preferred_buffer_formats = None;
    }
}

impl ObjectImpl for ToplevelClass {}
impl ToplevelImpl for ToplevelClass {}

#[derive(Default)]
pub struct InputClass {
    text: RefCell<String>,
    cursor: Cell<u32>,
    active: Cell<bool>,
    area: Cell<Option<Rect>>,
}

#[glib::object_subclass]
impl ObjectSubclass for InputClass {
    const NAME: &'static str = "OpenbnetPaneInput";
    type Type = PaneInput;
    type ParentType = InputMethodContext;

    fn class_init(class: &mut Self::Class) {
        let parent: &mut glib::Class<InputMethodContext> = class;
        // The crate's version leaves the caller's cursor variable unset
        // when the cursor is at the start.
        parent.as_mut().get_preedit_string = Some(preedit_string);
    }
}

impl ObjectImpl for InputClass {}

impl InputMethodContextImpl for InputClass {
    fn focus_in(&self) {
        self.active.set(true);
        self.report(self.area.get().unwrap_or(Rect { x: 0, y: 0, width: 0, height: 0 }));
    }

    fn focus_out(&self) {
        if self.active.replace(false) {
            self.area.set(None);
            send(&Message::TextInput { area: None });
        }
    }

    fn set_cursor_area(&self, x: i32, y: i32, width: i32, height: i32) {
        let length = |value: i32| u32::try_from(value).unwrap_or(0);
        let area =
            Rect { x: length(x), y: length(y), width: length(width), height: length(height) };
        if self.active.get() && self.area.get() != Some(area) {
            self.report(area);
        }
    }

    /// Not passed on: it is whatever the user typed, and no input method
    /// on the launcher's side asks for it.
    fn set_surrounding(&self, _text: &str, _cursor: u32, _selection: u32) {}

    fn preedit_string(&self) -> Option<PreeditString> {
        None
    }

    fn reset(&self) {
        self.text.borrow_mut().clear();
        self.cursor.set(0);
    }
}

impl InputClass {
    fn report(&self, area: Rect) {
        self.area.set(Some(area));
        send(&Message::TextInput { area: Some(area) });
    }

    fn set_preedit(&self, input: &PaneInput, text: &str, cursor: u32) {
        let was_empty = self.text.replace(text.to_owned()).is_empty();
        self.cursor.set(cursor);
        match (was_empty, text.is_empty()) {
            (true, true) => {}
            (true, false) => {
                input.emit_by_name::<()>("preedit-started", &[]);
                input.emit_by_name::<()>("preedit-changed", &[]);
            }
            (false, false) => input.emit_by_name::<()>("preedit-changed", &[]),
            (false, true) => {
                input.emit_by_name::<()>("preedit-changed", &[]);
                input.emit_by_name::<()>("preedit-finished", &[]);
            }
        }
    }
}

unsafe extern "C" fn preedit_string(
    input: *mut ffi::WPEInputMethodContext,
    text: *mut *mut c_char,
    underlines: *mut *mut glib::ffi::GList,
    cursor: *mut c_uint,
) {
    // SAFETY: WebKit passes the live context this function is installed on,
    // whose instance is ours, and either null or valid places for results.
    // It frees the text and the list.
    unsafe {
        let this = (*input.cast::<<InputClass as ObjectSubclass>::Instance>()).imp();
        let current = this.text.borrow();
        if !text.is_null() {
            *text = current.as_str().to_glib_full();
        }
        if !underlines.is_null() {
            *underlines = ptr::null_mut();
            if !current.is_empty() {
                let line = ffi::wpe_input_method_underline_new(0, current.len() as c_uint);
                *underlines = glib::ffi::g_list_prepend(ptr::null_mut(), line.cast());
            }
        }
        if !cursor.is_null() {
            *cursor = this.cursor.get();
        }
    }
}

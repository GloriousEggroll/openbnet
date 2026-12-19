// SPDX-License-Identifier: GPL-3.0-or-later
//! The few functions of the library that are used, by the names and forms
//! that Vivox's published documentation gives.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

use libloading::Library;

type Text = *mut c_char;
/// Turns a message into its text form.
type ToXml = unsafe extern "C" fn(*mut c_void, *mut Text) -> c_int;

/// The size of the settings that the library fills in by itself, and the
/// room given for them, should it take them for larger.
const SETTINGS: usize = 720;
const SETTINGS_ROOM: usize = 8192;

/// What a message is: its first number.
const RESPONSE: c_int = 2;
const EVENT: c_int = 3;

/// The requests made here. The library reads the text form of a request
/// only once one of its kind was made the other way.
const REQUESTS: [&str; 12] = [
    "connector_create",
    "account_anonymous_login",
    "account_logout",
    "sessiongroup_add_session",
    "sessiongroup_remove_session",
    "session_set_participant_mute_for_me",
    "connector_mute_local_mic",
    "aux_set_capture_device",
    "aux_set_render_device",
    "aux_set_mic_level",
    "aux_set_speaker_level",
    "connector_initiate_shutdown",
];

pub struct Sdk {
    to_request: unsafe extern "C" fn(*const c_char, *mut *mut c_void, *mut Text) -> c_int,
    issue: unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int,
    message: unsafe extern "C" fn(*mut *mut c_void) -> c_int,
    destroy: unsafe extern "C" fn(*mut c_void) -> c_int,
    response: ToXml,
    event: ToXml,
    free: unsafe extern "C" fn(*mut c_void) -> c_int,
    end: unsafe extern "C" fn() -> c_int,
    /// Never unloaded: it has threads of its own.
    _library: std::mem::ManuallyDrop<Library>,
}

/// A function of the library.
///
/// # Safety
///
/// `T` must be the function's type.
unsafe fn function<T: Copy>(library: &Library, name: &str) -> Result<T, String> {
    // SAFETY: as the caller promises.
    unsafe { library.get::<T>(name.as_bytes()) }.map(|found| *found).map_err(|e| e.to_string())
}

impl Sdk {
    /// Loads the library and starts it.
    pub fn load(path: &Path) -> Result<Sdk, String> {
        // SAFETY: the file was found to be the library these types are of,
        // by its hash. The settings are given more room than the library is
        // told of. The requests made are the library's own and stay.
        unsafe {
            let library = Library::new(path).map_err(|error| error.to_string())?;
            let settings: unsafe extern "C" fn(*mut c_void, usize) -> c_int =
                function(&library, "vx_get_default_config3")?;
            let start: unsafe extern "C" fn(*mut c_void, usize) -> c_int =
                function(&library, "vx_initialize3")?;
            let mut room = vec![0u64; SETTINGS_ROOM / 8];
            let code = settings(room.as_mut_ptr().cast(), SETTINGS);
            if code != 0 {
                return Err(format!("it gave no settings ({code})"));
            }
            let code = start(room.as_mut_ptr().cast(), SETTINGS);
            if code != 0 {
                return Err(format!("it did not start ({code})"));
            }
            for name in REQUESTS {
                let make: unsafe extern "C" fn(*mut *mut c_void) -> c_int =
                    function(&library, &format!("vx_req_{name}_create"))?;
                let mut request = std::ptr::null_mut();
                make(&mut request);
            }
            Ok(Sdk {
                to_request: function(&library, "vx_xml_to_request")?,
                issue: function(&library, "vx_issue_request3")?,
                message: function(&library, "vx_get_message")?,
                destroy: function(&library, "vx_destroy_message")?,
                response: function(&library, "vx_response_to_xml")?,
                event: function(&library, "vx_event_to_xml")?,
                free: function(&library, "vx_free")?,
                end: function(&library, "vx_uninitialize")?,
                _library: std::mem::ManuallyDrop::new(library),
            })
        }
    }

    /// Asks for something; the answer comes as a message. Whether the
    /// library took it.
    pub fn ask(&self, xml: &str) -> bool {
        let Ok(xml) = CString::new(xml) else { return false };
        let (mut request, mut error) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: the library writes a request of its own and perhaps a
        // text, which is given back to it; a request issued is its own
        // again.
        unsafe {
            (self.to_request)(xml.as_ptr(), &mut request, &mut error);
            if !error.is_null() {
                (self.free)(error.cast());
            }
            let mut waiting = 0;
            !request.is_null() && (self.issue)(request, &mut waiting) == 0
        }
    }

    /// The next thing that happened, as text.
    pub fn message(&self) -> Option<String> {
        // SAFETY: a message got is the caller's until it is given back, and
        // so is its text; its first number is its kind.
        unsafe {
            loop {
                let mut message = std::ptr::null_mut();
                if (self.message)(&mut message) != 0 || message.is_null() {
                    return None;
                }
                let to_xml = match *message.cast::<c_int>() {
                    RESPONSE => Some(self.response),
                    EVENT => Some(self.event),
                    _ => None,
                };
                let mut text: Text = std::ptr::null_mut();
                if let Some(to_xml) = to_xml {
                    to_xml(message, &mut text);
                }
                let found = (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned());
                if !text.is_null() {
                    (self.free)(text.cast());
                }
                (self.destroy)(message);
                if found.is_some() {
                    return found;
                }
            }
        }
    }

    pub fn end(&self) {
        // SAFETY: nothing is asked of the library after this.
        unsafe { (self.end)() };
    }
}

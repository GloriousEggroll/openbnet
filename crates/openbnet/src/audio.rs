// SPDX-License-Identifier: GPL-3.0-or-later
//! The computer's sound devices, through the PulseAudio client library.
//!
//! PipeWire's `pipewire-pulse` speaks the same protocol, so this reaches
//! PipeWire, PulseAudio and the desktops built on either (GNOME, KDE and
//! others) alike. The library is opened when needed rather than linked, so
//! openbnet builds without its development files and still starts where it
//! is missing; voice settings then say that no sound server was found.
//!
//! Nothing here runs unless asked: the device lists are read while the
//! Voice Chat settings are open, and the microphone is only heard during
//! their "Test Microphone".

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use std::time::{Duration, Instant};

use libloading::Library;

/// A device as the sound server knows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Device {
    /// The server's name for it, which stays the same between starts.
    pub name: String,
    /// What it is called for people.
    pub label: String,
}

/// Microphones and speakers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Devices {
    pub inputs: Vec<Device>,
    pub outputs: Vec<Device>,
}

/// The name openbnet goes by towards the sound server.
const CLIENT: &CStr = c"OpenBattlenet";
/// How long the sound server has to answer.
const WAIT: Duration = Duration::from_secs(3);

/// `pa_context_state_t`.
const CONTEXT_READY: c_int = 4;
const CONTEXT_FAILED: c_int = 5;
const CONTEXT_TERMINATED: c_int = 6;
/// `pa_operation_state_t`.
const OPERATION_RUNNING: c_int = 0;
/// `PA_CONTEXT_NOAUTOSPAWN`: openbnet does not start a sound server.
const NO_AUTOSPAWN: u32 = 1;
/// `PA_STREAM_RECORD`.
const RECORD: c_int = 2;
/// `PA_SAMPLE_FLOAT32LE`.
const FLOAT32LE: c_int = 5;
/// Samples a second of the microphone test.
const RATE: u32 = 48_000;
/// The microphone is measured this many times a second.
const READS_PER_SECOND: u32 = 30;

/// The beginning that `pa_source_info` and `pa_sink_info` share.
#[repr(C)]
struct InfoHead {
    name: *const c_char,
    index: u32,
    description: *const c_char,
}

/// `pa_sample_spec`.
#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

/// `pa_buffer_attr`.
#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

type InfoCallback = unsafe extern "C" fn(*mut c_void, *const InfoHead, c_int, *mut c_void);

fn open(name: &str) -> Result<Library, String> {
    // SAFETY: the PulseAudio libraries do nothing when loaded.
    unsafe { Library::new(name) }.map_err(|_| t!("No sound server was found.").to_owned())
}

/// A function of `library`, by its C name ending in a NUL.
///
/// # Safety
///
/// `T` must be the function's type.
unsafe fn function<T: Copy>(library: &Library, name: &[u8]) -> Result<T, String> {
    // SAFETY: as the caller promises.
    unsafe { library.get::<T>(name) }.map(|symbol| *symbol).map_err(|error| error.to_string())
}

/// The microphones and speakers, without the monitors of the speakers,
/// which are not microphones to anyone.
pub fn devices() -> Result<Devices, String> {
    let pulse = open("libpulse.so.0")?;
    // SAFETY: the types are those of the PulseAudio API (`pulse/context.h`,
    // `pulse/mainloop.h`, `pulse/introspect.h`); every object made here is
    // freed here, and the callbacks only run inside `pa_mainloop_iterate`
    // while their list lives.
    unsafe {
        let mainloop_new: unsafe extern "C" fn() -> *mut c_void =
            function(&pulse, b"pa_mainloop_new\0")?;
        let mainloop_get_api: unsafe extern "C" fn(*mut c_void) -> *mut c_void =
            function(&pulse, b"pa_mainloop_get_api\0")?;
        let mainloop_iterate: unsafe extern "C" fn(*mut c_void, c_int, *mut c_int) -> c_int =
            function(&pulse, b"pa_mainloop_iterate\0")?;
        let mainloop_free: unsafe extern "C" fn(*mut c_void) =
            function(&pulse, b"pa_mainloop_free\0")?;
        let context_new: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            function(&pulse, b"pa_context_new\0")?;
        let context_connect: unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            u32,
            *const c_void,
        ) -> c_int = function(&pulse, b"pa_context_connect\0")?;
        let context_get_state: unsafe extern "C" fn(*mut c_void) -> c_int =
            function(&pulse, b"pa_context_get_state\0")?;
        let context_disconnect: unsafe extern "C" fn(*mut c_void) =
            function(&pulse, b"pa_context_disconnect\0")?;
        let context_unref: unsafe extern "C" fn(*mut c_void) =
            function(&pulse, b"pa_context_unref\0")?;
        type List = unsafe extern "C" fn(*mut c_void, InfoCallback, *mut c_void) -> *mut c_void;
        let sources: List = function(&pulse, b"pa_context_get_source_info_list\0")?;
        let sinks: List = function(&pulse, b"pa_context_get_sink_info_list\0")?;
        let operation_get_state: unsafe extern "C" fn(*mut c_void) -> c_int =
            function(&pulse, b"pa_operation_get_state\0")?;
        let operation_unref: unsafe extern "C" fn(*mut c_void) =
            function(&pulse, b"pa_operation_unref\0")?;

        let mainloop = mainloop_new();
        if mainloop.is_null() {
            return Err(t!("No sound server was found.").to_owned());
        }
        let context = context_new(mainloop_get_api(mainloop), CLIENT.as_ptr());
        if context.is_null() {
            mainloop_free(mainloop);
            return Err(t!("No sound server was found.").to_owned());
        }
        let deadline = Instant::now() + WAIT;
        // Turns the loop until `done`, or the server is gone or slow.
        let turn = |done: &dyn Fn() -> bool| -> Result<(), String> {
            while !done() {
                if mainloop_iterate(mainloop, 0, ptr::null_mut()) < 0
                    || matches!(context_get_state(context), CONTEXT_FAILED | CONTEXT_TERMINATED)
                {
                    return Err(t!("No sound server was found.").to_owned());
                }
                if Instant::now() > deadline {
                    return Err(t!("The sound server did not answer.").to_owned());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        };
        let result = (|| {
            if context_connect(context, ptr::null(), NO_AUTOSPAWN, ptr::null()) < 0 {
                return Err(t!("No sound server was found.").to_owned());
            }
            turn(&|| context_get_state(context) == CONTEXT_READY)?;
            let mut found = Devices::default();
            for (list, into) in [(sources, &mut found.inputs), (sinks, &mut found.outputs)] {
                let operation = list(context, collect, (into as *mut Vec<Device>).cast());
                if operation.is_null() {
                    return Err(t!("The sound server did not list its devices.").to_owned());
                }
                let listed = turn(&|| operation_get_state(operation) != OPERATION_RUNNING);
                operation_unref(operation);
                listed?;
            }
            found.inputs.retain(|device| !device.name.ends_with(".monitor"));
            Ok(found)
        })();
        context_disconnect(context);
        context_unref(context);
        mainloop_free(mainloop);
        result
    }
}

/// Adds a device of a list, as the server gives them.
unsafe extern "C" fn collect(_: *mut c_void, info: *const InfoHead, end: c_int, into: *mut c_void) {
    if end != 0 || info.is_null() {
        return;
    }
    // SAFETY: `into` is the list passed with the request, and `info` lives
    // for the call.
    let (into, info) = unsafe { (&mut *into.cast::<Vec<Device>>(), &*info) };
    let read = |text: *const c_char| {
        // SAFETY: the server's strings end in a NUL.
        (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned())
    };
    let Some(name) = read(info.name) else { return };
    let label = read(info.description).filter(|label| !label.is_empty()).unwrap_or(name.clone());
    into.push(Device { name, label });
}

/// Listens to the microphone `device` (the system's default for `None`)
/// and hands `each` how loud each moment of it was, as the root mean square
/// of the samples (0 to 1), until `each` says to stop.
pub fn listen(device: Option<&str>, mut each: impl FnMut(f32) -> bool) -> Result<(), String> {
    let pulse = open("libpulse.so.0")?;
    let simple = open("libpulse-simple.so.0")?;
    // SAFETY: the types are those of `pulse/simple.h` and `pulse/error.h`;
    // the stream is freed before returning, and every read fills a buffer of
    // the size given.
    unsafe {
        let new: unsafe extern "C" fn(
            *const c_char,
            *const c_char,
            c_int,
            *const c_char,
            *const c_char,
            *const SampleSpec,
            *const c_void,
            *const BufferAttr,
            *mut c_int,
        ) -> *mut c_void = function(&simple, b"pa_simple_new\0")?;
        let read: unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_int) -> c_int =
            function(&simple, b"pa_simple_read\0")?;
        let free: unsafe extern "C" fn(*mut c_void) = function(&simple, b"pa_simple_free\0")?;
        let strerror: unsafe extern "C" fn(c_int) -> *const c_char =
            function(&pulse, b"pa_strerror\0")?;
        let explain = |error: c_int| {
            let text = strerror(error);
            if text.is_null() {
                format!("sound server error {error}")
            } else {
                CStr::from_ptr(text).to_string_lossy().into_owned()
            }
        };

        let device = device.map(CString::new).transpose().map_err(|error| error.to_string())?;
        let spec = SampleSpec { format: FLOAT32LE, rate: RATE, channels: 1 };
        let frames = (RATE / READS_PER_SECOND) as usize;
        let mut samples = vec![0f32; frames];
        let bytes = std::mem::size_of_val(samples.as_slice());
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: bytes as u32,
        };
        let mut error = 0;
        let stream = new(
            ptr::null(),
            CLIENT.as_ptr(),
            RECORD,
            device.as_ref().map_or(ptr::null(), |device| device.as_ptr()),
            c"Microphone test".as_ptr(),
            &spec,
            ptr::null(),
            &attr,
            &mut error,
        );
        if stream.is_null() {
            return Err(explain(error));
        }
        let result = loop {
            if read(stream, samples.as_mut_ptr().cast(), bytes, &mut error) < 0 {
                break Err(explain(error));
            }
            if !each(rms(&samples)) {
                break Ok(());
            }
        };
        free(stream);
        result
    }
}

/// How loud `samples` are together: their root mean square.
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|sample| sample * sample).sum();
    (sum / samples.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_is_the_root_mean_square() {
        assert_eq!(rms(&[]), 0.0);
        assert_eq!(rms(&[0.0; 8]), 0.0);
        assert!((rms(&[0.5, -0.5, 0.5, -0.5]) - 0.5).abs() < 1e-6);
        // A full sine wave: 1/√2.
        let sine: Vec<f32> =
            (0..480).map(|n| (n as f32 / 48.0 * std::f32::consts::TAU).sin()).collect();
        assert!((rms(&sine) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
    }

    #[test]
    fn the_shared_beginning_of_device_infos_is_laid_out_as_in_c() {
        // name, index (padded on 64-bit), description.
        assert_eq!(std::mem::offset_of!(InfoHead, index), size_of::<*const c_char>());
        assert_eq!(std::mem::offset_of!(InfoHead, description), 2 * size_of::<*const c_char>());
        assert_eq!(size_of::<SampleSpec>(), 12);
        assert_eq!(size_of::<BufferAttr>(), 20);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::ptr::{null, null_mut};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree};
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JobObjectBasicAccountingInformation, QueryInformationJobObject,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const LAUNCH_OPTIONS: &str = r"Software\Blizzard Entertainment\Battle.net\Launch Options";

/// The fixed second input games pass when they decrypt these values. Not a
/// secret: it is the same on every computer.
const ENTROPY: [u8; 16] = [
    0xc8, 0x76, 0xf4, 0xae, 0x4c, 0x95, 0x2e, 0xfe, 0xf2, 0xfa, 0x0f, 0x54, 0x19, 0xc0, 0x9c, 0x43,
];

/// Where the programs that the game started cannot be followed, the login
/// stays this long after the first one ends: long enough for a starter such
/// as Heroes of the Storm's to start the game, and for the game to read it.
const GRACE: Duration = Duration::from_secs(60);

/// Far more than a request needs.
const MAX_REQUEST: u64 = 64 * 1024;

/// No `Debug`: it holds the token.
#[derive(Deserialize)]
struct Request {
    key: String,
    #[serde(default)]
    values: BTreeMap<String, String>,
    #[serde(default)]
    secrets: BTreeMap<String, String>,
    /// Values of other programs' keys beside the game's, which stay.
    #[serde(default)]
    shared: BTreeMap<String, BTreeMap<String, String>>,
    exe: String,
    #[serde(default)]
    args: Vec<String>,
}

pub fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        return fail("the request file is missing from the command line");
    };
    let mut text = String::new();
    let read = File::open(&path)
        .and_then(|file| file.take(MAX_REQUEST).read_to_string(&mut text));
    // It holds the token: gone before anything else can go wrong.
    let removed = fs::remove_file(&path);
    if let Err(error) = read.map(|_| ()).and(removed) {
        return fail(&format!("could not take the request file: {error}"));
    }
    // The parser's own message could quote the input, so only say where.
    let request: Request = match serde_json::from_str(&text) {
        Ok(request) => request,
        Err(error) => return fail(&format!("bad request at column {}", error.column())),
    };
    let bad = |key: &String| key.is_empty() || key.contains('\\');
    if bad(&request.key) || request.shared.keys().any(bad) {
        return fail("bad request: key");
    }

    // A game without its login still works: it shows its own sign-in screen.
    match store(&request) {
        Ok(()) => eprintln!("openbnet-gamelogin: login stored for {}", request.key),
        Err(error) => eprintln!("openbnet-gamelogin: login not stored: {error}"),
    }

    // The game's program may only start the real one, and end at once: what
    // this starts is followed to the last program of the family.
    let family = Job::new();

    let mut game = Command::new(&request.exe);
    game.args(&request.args).stdin(Stdio::null());
    // Games look for their files relative to their own folder.
    if let Some(dir) = Path::new(&request.exe).parent() {
        game.current_dir(dir);
    }
    let started = Instant::now();
    let ended = game.status();
    if ended.is_ok() {
        match &family {
            Some(family) => family.wait_for_the_rest(),
            None => thread::sleep(GRACE.saturating_sub(started.elapsed())),
        }
    }
    // The launcher hands the login over anew each time, so none stays here.
    forget(&request);
    match ended {
        Ok(status) => ExitCode::from(status.code().map_or(1, |code| code.clamp(0, 255) as u8)),
        Err(error) => fail(&format!("could not start {}: {error}", request.exe)),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("openbnet-gamelogin: {message}");
    ExitCode::from(2)
}

fn store(request: &Request) -> io::Result<()> {
    for (program, values) in &request.shared {
        let key = Key::create(&format!(r"{LAUNCH_OPTIONS}\{program}"))?;
        for (name, value) in values {
            key.set(name, REG_SZ, &text(value))?;
        }
    }
    let key = Key::create(&format!(r"{LAUNCH_OPTIONS}\{}", request.key))?;
    for (name, value) in &request.values {
        key.set(name, REG_SZ, &text(value))?;
    }
    for (name, value) in &request.secrets {
        key.set(name, REG_BINARY, &protect(value.as_bytes())?)?;
    }
    Ok(())
}

/// Deletes the secrets [`store`] wrote. Best effort: they are encrypted.
fn forget(request: &Request) {
    if let Ok(key) = Key::create(&format!(r"{LAUNCH_OPTIONS}\{}", request.key)) {
        for name in request.secrets.keys() {
            key.delete(name);
        }
    }
}

/// NUL-terminated UTF-16.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A `REG_SZ` value's bytes.
fn text(value: &str) -> Vec<u8> {
    wide(value).iter().flat_map(|unit| unit.to_le_bytes()).collect()
}

/// Encrypts `data` for the current Windows user.
fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    let blob = |bytes: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let (input, entropy) = (blob(data), blob(&ENTROPY));
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: the input blobs describe live slices the call only reads, and
    // `output` is a valid place for the result. Null is allowed for the rest.
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            &entropy,
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success `output` describes a buffer of `cbData` bytes that
    // we own and must release with LocalFree; it is copied first.
    unsafe {
        let copy = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(copy)
    }
}

/// The programs that this one starts, and those that they start.
struct Job(HANDLE);

impl Job {
    /// Puts this program in a new job, which what it starts joins. `None`
    /// where that cannot be.
    fn new() -> Option<Job> {
        // SAFETY: no name and default security are allowed.
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return None;
        }
        let job = Job(job);
        // SAFETY: both handles are valid; the current process's is a pseudo
        // handle that needs no closing.
        let joined = unsafe { AssignProcessToJobObject(job.0, GetCurrentProcess()) };
        if joined == 0 {
            eprintln!("openbnet-gamelogin: cannot follow the game's programs");
            return None;
        }
        Some(job)
    }

    /// How many programs are in it, this one included.
    fn running(&self) -> Option<u32> {
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of_val(&info) as u32;
        // SAFETY: the handle is open and `info` is a place of `size` bytes.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size,
                null_mut(),
            )
        };
        (ok != 0).then_some(info.ActiveProcesses)
    }

    /// Returns once only this program is left.
    fn wait_for_the_rest(&self) {
        while self.running().is_some_and(|running| running > 1) {
            thread::sleep(Duration::from_secs(1));
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateJobObjectW and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Key {
    fn create(path: &str) -> io::Result<Key> {
        let path = wide(path);
        let mut key: HKEY = null_mut();
        // SAFETY: `path` is NUL-terminated and outlives the call; `key` is a
        // valid place for the handle. Null is allowed for the rest.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut key,
                null_mut(),
            )
        };
        check(status).map(|()| Key(key))
    }

    fn set(&self, name: &str, kind: u32, data: &[u8]) -> io::Result<()> {
        let name = wide(name);
        // SAFETY: the handle is open, `name` is NUL-terminated and `data` is
        // a live slice of the given length.
        check(unsafe {
            RegSetValueExW(self.0, name.as_ptr(), 0, kind, data.as_ptr(), data.len() as u32)
        })
    }
}

impl Key {
    fn delete(&self, name: &str) {
        let name = wide(name);
        // SAFETY: the handle is open and `name` is NUL-terminated.
        unsafe { RegDeleteValueW(self.0, name.as_ptr()) };
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle came from RegCreateKeyExW and is closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

fn check(status: u32) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

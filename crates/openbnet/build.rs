//! Builds in the GIPHY API key, so GIFs work without the user setting one.
//!
//! The key comes from `OPENBNET_GIPHY_KEY` at build time (a CI secret), else
//! from `GIPHY.key` at the top of the workspace, which is never committed.
//! Without either, none is built in and the user's own is needed.
//!
//! The key is kept scrambled in the program, so it is not there as plain
//! text for `strings` to show; anyone determined can still recover it, as
//! with any key a program sends.

use std::fmt::Write as _;
use std::path::Path;

const VARIABLE: &str = "OPENBNET_GIPHY_KEY";

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = root.join("GIPHY.key");
    println!("cargo:rerun-if-env-changed={VARIABLE}");
    println!("cargo:rerun-if-changed={}", file.display());

    let key = std::env::var(VARIABLE)
        .ok()
        .or_else(|| std::fs::read_to_string(&file).ok())
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric()));

    // A mask from the build's own time, so each build scrambles differently.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9e37_79b9_7f4a_7c15, |since| since.as_nanos() as u64)
        | 1;
    let mut state = seed;
    let mut mask = Vec::new();
    let mut scrambled = Vec::new();
    for byte in key.as_deref().unwrap_or("").bytes() {
        // xorshift64
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let m = (state >> 24) as u8;
        mask.push(m);
        scrambled.push(byte ^ m);
    }
    let list = |bytes: &[u8]| {
        bytes.iter().fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b},");
            out
        })
    };
    let code = format!(
        "/// The built-in GIPHY key, scrambled, and its mask.\n\
         pub(crate) const BUILT_IN_KEY: (&[u8], &[u8]) = (&[{}], &[{}]);\n",
        list(&scrambled),
        list(&mask),
    );
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("giphy_key.rs");
    std::fs::write(out, code).expect("the built-in key could not be written");
}

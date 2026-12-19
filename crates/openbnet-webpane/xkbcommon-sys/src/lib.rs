// SPDX-License-Identifier: GPL-3.0-or-later
//! A stand-in for the `xkbcommon-sys` crate, put in its place by the
//! workspace's `[patch.crates-io]`.
//!
//! `wpe-platform-sys` names two of its types in functions openbnet does not
//! call, and uses nothing else. The real crate generates its bindings while
//! building, for which it needs clang and some twenty more crates.

#![allow(non_camel_case_types)]

/// Only ever seen behind a pointer.
#[repr(C)]
pub struct xkb_keymap {
    _private: [u8; 0],
}

/// Only ever seen behind a pointer.
#[repr(C)]
pub struct xkb_state {
    _private: [u8; 0],
}

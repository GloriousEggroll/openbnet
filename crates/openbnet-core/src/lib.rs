// SPDX-License-Identifier: GPL-3.0-or-later
//! Protocol, format and catalog layer of openbnet.
//!
//! Everything here is implemented from public protocol documentation and from
//! observing the public, unauthenticated endpoints. Nothing in this crate
//! talks to an account service.

pub mod locale;
pub mod bpsv;
pub mod catalog;
pub mod cdn;
pub mod classic;
pub mod error;
pub mod install;
pub mod product_config;
pub mod ribbit;
pub mod transport;

pub use error::{Error, Result};

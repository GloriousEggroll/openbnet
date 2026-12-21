// SPDX-License-Identifier: GPL-3.0-or-later
//! Content layer of openbnet: build/CDN configs, BLTE, encoding and install
//! manifests.
//!
//! Implemented from the public format documentation (the wowdev.wiki pages
//! on TACT, BLTE and CASC) and checked against the public CDN. Every object
//! in this system is named by an MD5, so everything fetched here is verified
//! before it is trusted.
//!
//! The pipeline an installer follows:
//!
//! 1. [`fetch::resolve_build`] asks the version service for the build of a
//!    region and downloads its [build config](config::BuildConfig) and
//!    [CDN config](config::CdnConfig).
//! 2. The [encoding table](encoding::EncodingTable) maps content keys (MD5 of
//!    a file's bytes) to encoding keys (name of its [BLTE](blte) container
//!    on the CDN).
//! 3. The [install manifest](install::InstallManifest) lists the files to
//!    place on disk, filtered by [tags] such as platform and locale.
//! 4. The [download manifest](download::DownloadManifest) lists the encoded
//!    objects of the game's data, filtered by the same tags.
//! 5. The [archive indexes](index::ArchiveIndex) say where in the CDN's
//!    archives each object is.
//! 6. The [store](store::Store) keeps the game's data objects on the disk.
//!
//! Not covered: root/TVFS and patches.

pub mod blte;
pub mod config;
pub mod download;
pub mod encoding;
pub mod error;
pub mod file_db;
pub mod fetch;
pub mod index;
pub mod install;
pub mod key;
pub mod keys;
mod salsa20;
mod jenkins;
mod reader;
pub mod sqlite;
pub mod store;
pub mod tags;

pub use error::{Error, Result};
pub use key::Key;

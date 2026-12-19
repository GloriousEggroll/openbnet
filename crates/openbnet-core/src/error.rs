// SPDX-License-Identifier: GPL-3.0-or-later

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("request to {url} failed: {message}")]
    Http { url: String, message: String },

    #[error("malformed {what}: {detail}")]
    Format { what: &'static str, detail: String },

    #[error("`{0}` is not a valid product code")]
    InvalidProduct(String),

    #[error("product `{product}` has no build published for region `{region}`")]
    NoBuild { product: String, region: String },

    #[error("no CDN is published for product `{product}` in region `{region}`")]
    NoCdn { product: String, region: String },

    #[error("integrity check failed for {what}: expected {expected}, got {actual}")]
    Integrity {
        what: String,
        expected: String,
        actual: String,
    },

    #[error("unsafe path in remote data: {0:?}")]
    UnsafePath(String),

    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

impl Error {
    pub(crate) fn format(what: &'static str, detail: impl Into<String>) -> Self {
        Error::Format {
            what,
            detail: detail.into(),
        }
    }
}

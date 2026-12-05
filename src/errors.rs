use std::path::PathBuf;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("object '{0}' not found in store")]
    NotFound(String),

    #[error("no such file or directory: '{}'", path.display())]
    InvalidPath { path: PathBuf },

    #[error("invalid object id: expected 64-character hex string ({0})")]
    HexParse(#[from] hex::FromHexError),
}

impl Error {
    /// Returns the process exit code corresponding to this error.
    ///
    /// - `1` for [`Error::NotFound`] (clean lookup miss).
    /// - `2` for all other variants (fatal I/O, path, or input errors).
    pub fn exit_code(&self) -> std::process::ExitCode {
        match self {
            Error::NotFound(_) => std::process::ExitCode::from(1),
            Error::Io(_) | Error::InvalidPath { .. } | Error::HexParse(_) => {
                std::process::ExitCode::from(2)
            }
        }
    }
}

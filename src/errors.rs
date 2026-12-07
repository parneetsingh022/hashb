use std::{path::PathBuf, process::ExitCode};

use thiserror::Error;

use crate::STORAGE_ENV_VARIABLE;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("object '{0}' not found in store")]
    NotFound(String),

    #[error("no such file or directory: '{}'", path.display())]
    InvalidPath { path: PathBuf },

    #[error(
        "could not determine the default application data directory; \
             set {STORAGE_ENV_VARIABLE} or pass --path"
    )]
    NoDefaultStorageDir,

    #[error("invalid object id: expected 64-character hex string ({0})")]
    HexParse(#[from] hex::FromHexError),
}

impl Error {
    pub const EXIT_NOT_FOUND: u8 = 1;
    pub const EXIT_FAILURE: u8 = 2;

    /// Returns the process exit code corresponding to this error.
    ///
    /// - `1` for [`Error::NotFound`] (clean lookup miss).
    /// - `2` for all other variants (fatal I/O, path, or input errors).
    pub fn exit_code(&self) -> ExitCode {
        match self {
            Error::NotFound(_) => ExitCode::from(Self::EXIT_NOT_FOUND),
            Error::Io(_)
            | Error::InvalidPath { .. }
            | Error::NoDefaultStorageDir
            | Error::HexParse(_) => ExitCode::from(Self::EXIT_FAILURE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn not_found_returns_exit_code_1() {
        assert_eq!(Error::NotFound("abc".into()).exit_code(), ExitCode::from(1));
    }

    #[test]
    fn fatal_errors_return_exit_code_2() {
        assert_eq!(
            Error::Io(io::Error::other("disk error")).exit_code(),
            ExitCode::from(2)
        );
        assert_eq!(
            Error::InvalidPath {
                path: "/bad".into()
            }
            .exit_code(),
            ExitCode::from(2)
        );
        assert_eq!(
            Error::HexParse(hex::FromHexError::OddLength).exit_code(),
            ExitCode::from(2)
        );

        assert_eq!(Error::NoDefaultStorageDir.exit_code(), ExitCode::from(2));
    }

    #[test]
    fn error_messages_format_cleanly() {
        let not_found = Error::NotFound("deadbeef".into()).to_string();
        assert!(not_found.contains("deadbeef"));
        assert!(not_found.contains("not found"));

        let invalid_path = Error::InvalidPath {
            path: "/missing/file".into(),
        }
        .to_string();
        assert!(invalid_path.contains("/missing/file"));

        let hex_err = Error::HexParse(hex::FromHexError::OddLength).to_string();
        assert!(hex_err.contains("Odd number of digits"));
    }
}

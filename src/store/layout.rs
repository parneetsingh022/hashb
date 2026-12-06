use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use directories::ProjectDirs;

use crate::{
    errors::{Error, Result},
    object::ObjectId,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Layout {
    storage_dir: PathBuf,
    objects_dir: PathBuf,
    temp_dir: PathBuf,
}

impl Layout {
    /// Resolves and validates the storage layout using standard precedence rules.
    ///
    /// Selects the root storage directory in the following order:
    /// 1. Explicit `cli_path` override, if provided.
    /// 2. The `HASHB_DEFAULT_STORAGE` environment variable, if set.
    /// 3. The platform-specific local application data directory.
    ///
    /// This method validates that any explicit or environment-configured path points
    /// to an existing directory, but does not create the internal `objects` or
    /// `tmp` subdirectories on disk. Call [`Layout::ensure_dirs`] to initialize the
    /// directory structure.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidPath`] if `cli_path` or `HASHB_DEFAULT_STORAGE` is
    /// empty or does not refer to an existing directory, or an I/O error if the
    /// OS default data directory cannot be determined.
    pub fn resolve(cli_path: Option<impl AsRef<Path>>) -> Result<Self> {
        let env_path = env::var_os(STORAGE_ENV_VARIABLE);
        Self::resolve_from(
            cli_path.as_ref().map(AsRef::as_ref),
            env_path.as_deref().map(Path::new),
        )
    }

    /// Creates a `Layout` anchored at the given `storage_dir`.
    ///
    /// Derives the internal `objects` and `tmp` subdirectories directly from
    /// `storage_dir` without checking environment variables, validating existence,
    /// or touching the filesystem. Call [`Layout::ensure_dirs`] to create the
    /// directories on disk, or use [`Layout::resolve`] to discover and validate a
    /// storage location from CLI overrides, environment variables, or the OS default.
    pub fn with_root(storage_dir: impl AsRef<Path>) -> Self {
        let storage_dir = storage_dir.as_ref().to_path_buf();
        let objects_dir = storage_dir.join("objects");
        let temp_dir = storage_dir.join("tmp");

        Self {
            storage_dir,
            objects_dir,
            temp_dir,
        }
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        fs::create_dir_all(&self.objects_dir)?;
        fs::create_dir_all(&self.temp_dir)?;

        Ok(())
    }

    pub fn object_path(&self, id: ObjectId) -> PathBuf {
        let hash = id.to_string();

        self.objects_dir.join(&hash[..2]).join(&hash[2..])
    }

    pub fn temp_path(&self) -> &Path {
        &self.temp_dir
    }

    /// Pure resolution helper so unit tests never touch process environment variables.
    fn resolve_from(path: Option<&Path>, env_path: Option<&Path>) -> Result<Self> {
        let storage_dir = match path {
            Some(path) if path.is_dir() => path.to_path_buf(),
            Some(path) => {
                return Err(Error::InvalidPath {
                    path: path.to_path_buf(),
                });
            }
            None => get_storage_dir(env_path.map(Path::new))?,
        };

        Ok(Layout::with_root(storage_dir))
    }
}

const STORAGE_ENV_VARIABLE: &str = "HASHB_DEFAULT_STORAGE";

/// Resolves the storage directory, prioritizing the environment override.
///
/// Uses `env_path` when provided, otherwise falls back to the system default.
/// Returns an error if the provided path is empty.
fn get_storage_dir(env_path: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = env_path {
        if !path.is_dir() {
            return Err(Error::InvalidPath {
                path: path.to_path_buf(),
            });
        }
        return Ok(path.to_path_buf());
    }

    system_storage_dir()
}

/// Returns the platform-specific default storage directory for hashb.
///
/// Uses the operating system's local application data directory.
/// Returns an error if the directory cannot be determined.
fn system_storage_dir() -> Result<PathBuf> {
    let dirs = ProjectDirs::from("", "", "hashb").ok_or_else(|| {
        io::Error::other(format!(
            "Could not determine the default application data directory. \
             Set the {STORAGE_ENV_VARIABLE} environment variable to specify a storage directory."
        ))
    })?;

    Ok(dirs.data_local_dir().to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_derives_expected_paths() {
        let base = Path::new("/tmp/hashb-store");
        let layout = Layout::with_root(base);

        assert_eq!(layout.storage_dir, base);
        assert_eq!(layout.objects_dir, base.join("objects"));
        assert_eq!(layout.temp_dir, base.join("tmp"));
        assert_eq!(layout.temp_path(), base.join("tmp"));
    }

    #[test]
    fn ensure_dirs_creates_objects_and_tmp_directories() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let layout = Layout::with_root(dir.path());

        assert!(!layout.objects_dir.exists());
        assert!(!layout.temp_dir.exists());

        layout.ensure_dirs()?;

        assert!(layout.objects_dir.is_dir());
        assert!(layout.temp_dir.is_dir());

        Ok(())
    }

    #[test]
    fn ensure_dirs_is_idempotent() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let layout = Layout::with_root(dir.path());

        layout.ensure_dirs()?;
        layout.ensure_dirs()?;

        assert!(layout.objects_dir.is_dir());
        assert!(layout.temp_dir.is_dir());

        Ok(())
    }

    #[test]
    fn ensure_dirs_fails_when_base_path_is_a_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file_path = dir.path().join("not-a-dir");
        fs::write(&file_path, b"data")?;

        let layout = Layout::with_root(&file_path);
        assert!(layout.ensure_dirs().is_err());

        Ok(())
    }

    #[test]
    fn object_path_uses_two_char_hex_fanout() {
        let layout = Layout::with_root("/tmp/hashb-store");
        let mut bytes = [0u8; 32];
        bytes[0] = 0xab;
        bytes[1] = 0xcd;
        bytes[31] = 0xef;

        let id = ObjectId::new(bytes);
        let hex = id.to_string();

        let expected = Path::new("/tmp/hashb-store")
            .join("objects")
            .join("ab")
            .join(&hex[2..]);

        assert_eq!(layout.object_path(id), expected);
    }

    #[test]
    fn system_storage_dir_uses_platform_default() -> anyhow::Result<()> {
        let actual = system_storage_dir()?;

        let expected = ProjectDirs::from("", "", "hashb")
            .ok_or_else(|| anyhow::anyhow!("Could not determine project directory"))?
            .data_local_dir()
            .to_path_buf();

        assert_eq!(actual, expected);

        Ok(())
    }

    #[test]
    fn resolve_uses_system_default_when_none() -> Result<()> {
        let expected = Layout::with_root(system_storage_dir()?);
        let actual = Layout::resolve_from(None, None)?;

        assert_eq!(actual, expected);

        Ok(())
    }

    #[test]
    fn resolve_rejects_empty_cli_and_env_paths() {
        let cli_err = Layout::resolve_from(Some(Path::new("")), None);
        assert!(matches!(
            cli_err,
            Err(Error::InvalidPath { ref path }) if path.as_os_str().is_empty()
        ));

        let env_err = Layout::resolve_from(None, Some(Path::new("")));
        assert!(matches!(
            env_err,
            Err(Error::InvalidPath { ref path }) if path.as_os_str().is_empty()
        ));
    }

    #[test]
    fn resolve_uses_env_path_when_cli_is_none() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let actual = Layout::resolve_from(None, Some(dir.path()))?;

        assert_eq!(actual, Layout::with_root(dir.path()));

        Ok(())
    }

    #[test]
    fn resolve_prefers_cli_path_over_env_path() -> Result<()> {
        let cli_dir = tempfile::tempdir()?;
        let env_dir = tempfile::tempdir()?;

        let actual = Layout::resolve_from(Some(cli_dir.path()), Some(env_dir.path()))?;

        assert_eq!(actual, Layout::with_root(cli_dir.path()));

        Ok(())
    }

    #[test]
    fn resolve_rejects_nonexistent_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nonexistent");

        assert!(!path.exists());

        let result = Layout::resolve_from(Some(&path), None);
        assert!(matches!(
            result,
            Err(Error::InvalidPath { path: err_path }) if err_path == path
        ));

        Ok(())
    }

    #[test]
    fn resolve_rejects_regular_file_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("not-a-directory");
        fs::write(&file, b"data")?;

        let result = Layout::resolve_from(Some(&file), None);

        assert!(matches!(
            result,
            Err(Error::InvalidPath { ref path }) if path == &file
        ));

        Ok(())
    }
}

use directories::ProjectDirs;
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use tempfile::NamedTempFile;

use crate::{
    errors::{Error, Result},
    hash::Hasher,
    object::{Object, ObjectId, ObjectKind},
    read::ObjectReader,
};

pub(crate) const BUFFER_SIZE: usize = 64 * 1024; // 64 kb buffer

const STORAGE_ENV_VARIABLE: &str = "HASHB_DEFAULT_STORAGE";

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

/// Resolves the storage directory, prioritizing the environment override.
///
/// Uses `env_path` when provided, otherwise falls back to the system default.
/// Returns an error if the provided path is empty.
fn get_storage_dir(env_path: Option<&Path>) -> Result<PathBuf> {
    // check path in env variable
    if let Some(path) = env_path {
        if path.as_os_str().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "HASHB_DEFAULT_STORAGE cannot be empty",
            )
            .into());
        }
        return Ok(PathBuf::from(path));
    }

    // Revert to default storage directory
    system_storage_dir()
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ObjectStore {
    root: PathBuf,
    temp_dir: PathBuf,
    objects_dir: PathBuf,
}

impl ObjectStore {
    pub fn new(root: Option<impl AsRef<Path>>) -> Result<Self> {
        // Choose system storage directory unless specified by the user
        // using `--path` option.
        let root_path = match root {
            Some(path) if path.as_ref().is_dir() => path.as_ref().to_path_buf(),
            Some(path) => {
                return Err(Error::InvalidPath {
                    path: path.as_ref().to_path_buf(),
                });
            }
            None => {
                let env_path = env::var_os(STORAGE_ENV_VARIABLE);
                get_storage_dir(env_path.as_deref().map(Path::new))?
            }
        };

        let temp_dir = root_path.join("tmp");
        let objects_dir = root_path.join("objects");

        // We only check/create temp once to avoid
        // IO checking overhead during put.
        fs::create_dir_all(&temp_dir)?;
        fs::create_dir_all(&objects_dir)?;

        Ok(Self {
            root: root_path.to_path_buf(),
            temp_dir,
            objects_dir,
        })
    }

    pub fn put(&self, mut source: impl Read) -> Result<Object> {
        let mut buffer = [0u8; BUFFER_SIZE];

        self.put_with_buffer(&mut source, &mut buffer)
    }

    pub fn get(&self, id: ObjectId) -> Result<ObjectReader> {
        let path = self.object_path(id);

        let file = std::fs::File::open(&path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                Error::NotFound(id.to_string())
            } else {
                error.into()
            }
        })?;

        let metadata = file.metadata()?;
        let size = metadata
            .len()
            .try_into()
            .map_err(|_| io::Error::other("object is too large"))?;

        let object = Object::new(id, ObjectKind::Blob, size);
        let reader: Box<dyn Read + Send> = Box::new(file);

        Ok(ObjectReader { object, reader })
    }

    pub fn get_to<W: Write>(&self, id: ObjectId, mut destination: W) -> Result<u64> {
        let mut reader = self.get(id)?;
        Ok(io::copy(&mut reader, &mut destination)?)
    }

    fn put_with_buffer(&self, mut source: impl Read, buffer: &mut [u8]) -> Result<Object> {
        let mut temp = NamedTempFile::new_in(&self.temp_dir)?;
        let mut hasher = Hasher::new();
        let mut size: usize = 0;

        // Stream chunk-by-chunk from the source to BOTH the temp file and hasher
        loop {
            let bytes_read = match source.read(buffer) {
                Ok(0) => break, // EOF
                Ok(n) => n,
                // Retry immediately if the read was interrupted by an OS signal
                Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            };

            let chunk = &buffer[..bytes_read];
            hasher.update(chunk);
            temp.write_all(chunk)?;

            size += bytes_read;
        }

        let object_id = hasher.finalize();
        let object = Object::new(object_id, ObjectKind::Blob, size);
        let obj_path = self.object_path(object.id());

        // Early return pattern for identical objects
        if !obj_path.exists() {
            if let Some(parent) = obj_path.parent() {
                fs::create_dir_all(parent)?;
            }

            match temp.persist_noclobber(&obj_path) {
                Ok(_) => {}
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.error.into()),
            }
        }

        Ok(object)
    }

    fn object_path(&self, id: ObjectId) -> PathBuf {
        let hash = id.to_string();

        self.objects_dir.join(&hash[..2]).join(&hash[2..])
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    /// Helper function purely for generating IDs in tests
    fn hash_test_data(data: &[u8]) -> ObjectId {
        let mut hasher = Hasher::new();
        hasher.update(data);
        hasher.finalize()
    }

    /// A mock reader that simulates an OS interrupt once before yielding data.
    struct InterruptingReader {
        has_interrupted: bool,
        inner_data: &'static [u8],
    }

    impl Read for InterruptingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if !self.has_interrupted {
                self.has_interrupted = true;
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "simulated OS interrupt",
                ));
            }
            let mut inner_slice = self.inner_data;
            let bytes_read = inner_slice.read(buf)?;
            self.inner_data = inner_slice;
            Ok(bytes_read)
        }
    }

    /// A mock reader that simulates an unrecoverable I/O error on every read attempt.
    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulated hard failure",
            ))
        }
    }

    /// A mock writer that simulates an unrecoverable I/O error on write.
    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "simulated write failure",
            ))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn new_initializes_internal_directories() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let expected_base = dir.path();
        let expected_temp = expected_base.join("tmp");
        let expected_objects = expected_base.join("objects");

        // Verify physical creation
        assert!(expected_temp.is_dir());

        // Verify internal state
        assert_eq!(store.temp_dir, expected_temp);
        assert_eq!(store.objects_dir, expected_objects);

        Ok(())
    }

    #[test]
    fn new_fails_if_custom_root_does_not_exist() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let non_existent_path = dir.path().join("does_not_exist");

        assert!(!non_existent_path.exists());

        let result = ObjectStore::new(Some(&non_existent_path));

        assert!(matches!(result, Err(Error::InvalidPath { .. })));
        assert!(!non_existent_path.exists());

        Ok(())
    }

    #[test]
    fn new_succeeds_if_root_exists() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let result = ObjectStore::new(Some(dir.path()));

        assert!(result.is_ok());
        Ok(())
    }

    #[test]
    fn object_path_uses_hash_prefix() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        // Use the test helper here
        let id = hash_test_data(b"Hello World");
        let hash = id.to_string();

        let expected = dir.path().join("objects").join(&hash[..2]).join(&hash[2..]);

        assert_eq!(store.object_path(id), expected);

        Ok(())
    }

    #[test]
    fn put_stores_object() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let data = b"Hello World";

        // put() now reads the stream and returns the Object metadata
        let object = store.put(&data[..])?;
        let path = store.object_path(object.id()); // Or object.id() if you made it private with a getter

        assert!(path.is_file());
        assert_eq!(fs::read(path)?, data);

        Ok(())
    }

    #[test]
    fn put_creates_parent_directories() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let object = store.put(&b"Hello World"[..])?;
        let path = store.object_path(object.id());

        assert!(path.parent().unwrap().is_dir());

        Ok(())
    }

    #[test]
    fn put_existing_object_succeeds() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let data = b"Hello World";

        let object1 = store.put(&data[..])?;
        let object2 = store.put(&data[..])?; // Second put

        assert_eq!(object1.id(), object2.id());
        assert_eq!(fs::read(store.object_path(object1.id()))?, data);

        Ok(())
    }

    #[test]
    fn put_does_not_overwrite_existing_object() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let data = b"Hello World";

        // Predict the ID before we stream it
        let expected_id = hash_test_data(data);
        let path = store.object_path(expected_id);

        // Intentionally poison the cache
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, b"Existing contents")?;

        // The engine should see the file exists and skip the rename
        store.put(&data[..])?;

        assert_eq!(fs::read(path)?, b"Existing contents");

        Ok(())
    }

    #[test]
    fn put_leaves_no_temp_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let data = b"Hello World";

        let object = store.put(&data[..])?;
        store.put(&data[..])?;

        let path = store.object_path(object.id());

        // Ensure the objects directory only has the final blob
        assert_eq!(fs::read_dir(path.parent().unwrap())?.count(), 1);

        // Ensure our new dedicated `tmp/` folder is empty after streams finish
        let tmp_dir = dir.path().join("tmp");
        assert_eq!(fs::read_dir(tmp_dir)?.count(), 0);

        Ok(())
    }

    #[test]
    fn put_empty_object() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let object = store.put(&b""[..])?;
        let path = store.object_path(object.id());

        assert!(path.is_file());
        assert!(fs::read(path)?.is_empty());
        assert_eq!(object.size(), 0);

        Ok(())
    }

    #[test]
    fn put_existing_object_cleans_up_temp_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let data = b"Hello world";

        // write normally
        let object = store.put(&data[..])?;

        // Try to write again. It will write to a temp file,
        // realize the hash already exists, and discard the temp file.
        store.put(&data[..])?;

        // Verify the objects directory has exactly 1 file (no duplicates)
        let obj_path = store.object_path(object.id());
        assert_eq!(fs::read_dir(obj_path.parent().unwrap())?.count(), 1);

        // Verify the tmp directory is completely empty
        let tmp_dir = dir.path().join("tmp");
        assert_eq!(fs::read_dir(tmp_dir)?.count(), 0);

        Ok(())
    }

    #[test]
    fn put_tracks_object_size() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        // "Hello World" is exactly 11 bytes
        let data = b"Hello World";
        let object = store.put(&data[..])?;

        assert_eq!(object.size(), 11);

        Ok(())
    }

    #[test]
    fn put_recovers_from_interrupted_read() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let data = b"Resilient streaming";
        let reader = InterruptingReader {
            has_interrupted: false,
            inner_data: data,
        };

        let object = store.put(reader).expect(
            "store.put failed: it should have ignored the Interrupted error and completed the read",
        );

        assert_eq!(object.size(), data.len());
        let obj_path = store.object_path(object.id());
        assert_eq!(std::fs::read(obj_path)?, data);

        Ok(())
    }

    #[test]
    fn put_handles_large_streams_across_chunk_boundaries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        // Create a payload larger than the 64KB buffer
        let size = 100 * 1024;
        let data: Vec<u8> = (0..size).map(|i| (i % 256) as u8).collect();

        let object = store.put(&data[..])?;

        assert_eq!(object.size(), size);

        let path = store.object_path(object.id());
        assert_eq!(fs::read(path)?, data);

        Ok(())
    }

    #[test]
    fn put_bubbles_up_hard_read_errors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let result = store.put(FailingReader);

        assert!(result.is_err());
        if let Err(Error::Io(e)) = result {
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        } else {
            panic!("Expected Io error variant");
        }

        Ok(())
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
    fn get_storage_dir_uses_system_default_when_none() -> Result<()> {
        let expected = system_storage_dir()?;
        let actual = get_storage_dir(None)?;

        assert_eq!(actual, expected);

        Ok(())
    }

    #[test]
    fn get_storage_dir_rejects_empty_path() {
        let result = get_storage_dir(Some(Path::new("")));

        assert!(matches!(
            result,
            Err(Error::Io(ref err)) if err.kind() == io::ErrorKind::InvalidInput
        ));
    }

    #[test]
    fn get_storage_dir_uses_env_path() -> Result<()> {
        let dir = tempfile::tempdir()?;

        let actual = get_storage_dir(Some(dir.path()))?;

        assert_eq!(actual, dir.path());

        Ok(())
    }

    #[test]
    fn get_storage_dir_accepts_nonexistent_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nonexistent");

        assert!(!path.exists());

        let actual = get_storage_dir(Some(&path))?;

        assert_eq!(actual, path);
        assert!(!path.exists());

        Ok(())
    }

    #[test]
    fn get_retrieves_stored_object() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let data = b"Hello World";

        let stored = store.put(&data[..])?;
        let mut reader = store.get(stored.id())?;

        assert_eq!(reader.object.id(), stored.id());
        assert_eq!(reader.object.size(), data.len());

        let mut retrieved = Vec::new();
        reader.read_to_end(&mut retrieved)?;
        assert_eq!(retrieved, data);

        Ok(())
    }

    #[test]
    fn get_retrieves_empty_object() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let stored = store.put(&b""[..])?;
        let mut reader = store.get(stored.id())?;

        assert_eq!(reader.object.id(), stored.id());
        assert_eq!(reader.object.size(), 0);

        let mut retrieved = Vec::new();
        reader.read_to_end(&mut retrieved)?;
        assert!(retrieved.is_empty());

        Ok(())
    }

    #[test]
    fn get_retrieves_large_object_across_chunk_boundaries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let size = 100 * 1024;
        let data: Vec<u8> = (0..size).map(|i| (i % 256) as u8).collect();

        let stored = store.put(&data[..])?;
        let mut reader = store.get(stored.id())?;

        assert_eq!(reader.object.size(), size);

        let mut retrieved = Vec::new();
        reader.read_to_end(&mut retrieved)?;
        assert_eq!(retrieved, data);

        Ok(())
    }

    #[test]
    fn get_returns_not_found_for_missing_object() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let missing_id = hash_test_data(b"does not exist");

        let result = store.get(missing_id);

        assert!(matches!(
            result,
            Err(Error::NotFound(ref id)) if id == &missing_id.to_string()
        ));

        Ok(())
    }

    #[test]
    fn get_bubbles_up_non_not_found_io_errors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let id = hash_test_data(b"corrupted entry");
        let path = store.object_path(id);

        // Place a directory where the object file should be so opening/reading fails
        // with an I/O error other than NotFound
        fs::create_dir_all(&path)?;

        let result = store.get(id);

        // On Unix, opening a directory succeeds and reading fails; on Windows, opening fails.
        // Either way, it must not be mapped to Error::NotFound.
        match result {
            Err(Error::NotFound(_)) => panic!("Expected non-NotFound error"),
            Err(_) => {}
            Ok(mut reader) => {
                let mut buf = Vec::new();
                assert!(reader.read_to_end(&mut buf).is_err());
            }
        }

        Ok(())
    }

    #[test]
    fn get_to_copies_object_to_writer() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let data = b"Streaming directly to writer";

        let stored = store.put(&data[..])?;
        let mut output = Vec::new();

        let bytes_written = store.get_to(stored.id(), &mut output)?;

        assert_eq!(bytes_written, data.len() as u64);
        assert_eq!(output, data);

        Ok(())
    }

    #[test]
    fn get_to_copies_empty_object() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let stored = store.put(&b""[..])?;
        let mut output = Vec::new();

        let bytes_written = store.get_to(stored.id(), &mut output)?;

        assert_eq!(bytes_written, 0);
        assert!(output.is_empty());

        Ok(())
    }

    #[test]
    fn get_to_copies_large_object_across_chunk_boundaries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();

        let size = 100 * 1024;
        let data: Vec<u8> = (0..size).map(|i| (i % 256) as u8).collect();

        let stored = store.put(&data[..])?;
        let mut output = Vec::new();

        let bytes_written = store.get_to(stored.id(), &mut output)?;

        assert_eq!(bytes_written, size as u64);
        assert_eq!(output, data);

        Ok(())
    }

    #[test]
    fn get_to_returns_not_found_for_missing_object() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let missing_id = hash_test_data(b"missing object");
        let mut output = Vec::new();

        let result = store.get_to(missing_id, &mut output);

        assert!(matches!(
            result,
            Err(Error::NotFound(ref id)) if id == &missing_id.to_string()
        ));
        assert!(output.is_empty());

        Ok(())
    }

    #[test]
    fn get_to_bubbles_up_writer_errors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ObjectStore::new(Some(dir.path())).unwrap();
        let stored = store.put(&b"Hello World"[..])?;

        let result = store.get_to(stored.id(), FailingWriter);

        assert!(matches!(
            result,
            Err(Error::Io(ref err)) if err.kind() == io::ErrorKind::WriteZero
        ));

        Ok(())
    }
}

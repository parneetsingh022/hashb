mod common;

use predicates::prelude::*;
use tempfile::tempdir;

use crate::common::{get_blake3_hash, hashb};

#[test]
fn test_get_prints_object_contents_to_stdout() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;
    let payload = "round-trip cli payload";
    let hash = get_blake3_hash(payload);

    hashb(workspace.path())?
        .arg("put")
        .write_stdin(payload)
        .assert()
        .success();

    hashb(workspace.path())?
        .arg("get")
        .arg(&hash)
        .assert()
        .success()
        .stdout(predicate::eq(payload));

    Ok(())
}

#[test]
fn test_get_preserves_binary_bytes() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;
    let binary_payload: Vec<u8> = (0..=255).collect();
    let hash = blake3::hash(&binary_payload).to_hex().to_string();

    hashb(workspace.path())?
        .arg("put")
        .write_stdin(binary_payload.as_slice())
        .assert()
        .success();

    hashb(workspace.path())?
        .arg("get")
        .arg(&hash)
        .assert()
        .success()
        .stdout(predicate::eq(binary_payload));

    Ok(())
}

#[test]
fn test_get_from_custom_store() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;
    let store_path = workspace.path().join("custom_store");
    std::fs::create_dir(&store_path)?;

    let payload = "stored in custom path";
    let hash = get_blake3_hash(payload);

    hashb(workspace.path())?
        .arg("--path")
        .arg(&store_path)
        .arg("put")
        .write_stdin(payload)
        .assert()
        .success();

    hashb(workspace.path())?
        .arg("--path")
        .arg(&store_path)
        .arg("get")
        .arg(&hash)
        .assert()
        .success()
        .stdout(predicate::eq(payload));

    Ok(())
}

#[test]
fn test_get_fails_when_object_not_found() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;
    let missing_hash = blake3::hash(b"never stored").to_hex().to_string();

    hashb(workspace.path())?
        .arg("get")
        .arg(&missing_hash)
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());

    Ok(())
}

#[test]
fn test_get_fails_on_invalid_hash_argument() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;

    hashb(workspace.path())?
        .arg("get")
        .arg("not-a-valid-blake3-hash")
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());

    Ok(())
}

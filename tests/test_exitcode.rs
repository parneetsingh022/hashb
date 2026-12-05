mod common;

use std::fs;

use predicates::prelude::*;
use tempfile::tempdir;

use crate::common::{get_blake3_hash, hashb};

#[test]
fn test_success_returns_exitcode_0() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;
    let input_file = workspace.path().join("sample.txt");
    let payload = "hello hashb";
    fs::write(&input_file, payload)?;

    let hash = get_blake3_hash(payload);

    hashb(workspace.path())?
        .arg("put")
        .arg(&input_file)
        .assert()
        .code(0)
        .stdout(predicate::str::contains(&hash));

    hashb(workspace.path())?
        .arg("get")
        .arg(&hash)
        .assert()
        .code(0)
        .stdout(payload);

    Ok(())
}

#[test]
fn test_object_not_found_returns_exitcode_1() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;
    let hash = get_blake3_hash("test payload");

    hashb(workspace.path())?
        .arg("get")
        .arg(&hash)
        .assert()
        .code(1)
        .stderr(predicate::str::contains("not found"));

    Ok(())
}

#[test]
fn test_missing_input_file_returns_exitcode_2() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;
    let missing_file = workspace.path().join("does_not_exist.txt");

    hashb(workspace.path())?
        .arg("put")
        .arg(&missing_file)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("failed to open"));

    Ok(())
}

#[test]
fn test_invalid_object_id_arg_returns_exitcode_2() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = tempdir()?;

    hashb(workspace.path())?
        .arg("get")
        .arg("not-a-valid-blake3-hex")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid value"));

    Ok(())
}

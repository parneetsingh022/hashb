#![allow(dead_code)]

use assert_cmd::Command;
use std::path::{Path, PathBuf};

pub const BIN_NAME: &str = env!("CARGO_PKG_NAME");

/// Creates a pre-configured `hashb` command isolated to `workspace`.
pub fn hashb(workspace: &Path) -> Result<Command, Box<dyn std::error::Error>> {
    let mut cmd = Command::cargo_bin(BIN_NAME)?;
    cmd.current_dir(workspace)
        .env("HASHB_DEFAULT_STORAGE", workspace);
    Ok(cmd)
}

/// Computes the expected on-disk object path for a given hex hash inside `store_root`.
pub fn stored_object_path(store_root: &Path, hex_hash: &str) -> PathBuf {
    let (dir, file_name) = hex_hash.split_at(2);
    store_root.join("objects").join(dir).join(file_name)
}

pub fn get_blake3_hash(payload: impl AsRef<[u8]>) -> String {
    blake3::hash(payload.as_ref()).to_hex().to_string()
}

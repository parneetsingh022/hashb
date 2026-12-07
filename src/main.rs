pub mod errors;

mod cli;
mod hash;
mod object;
mod read;
mod store;

use std::{
    fs::File,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::Context;
use clap::Parser;

use crate::{
    cli::{Cli, Command},
    errors::Error,
    object::ObjectId,
    store::ObjectStore,
};

pub(crate) const STORAGE_ENV_VARIABLE: &str = "HASHB_DEFAULT_STORAGE";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        // Exit silently when a downstream consumer closes stdout early (e.g., `hashb get <id> | head`).
        // Rust ignores SIGPIPE by default, surfacing it as `io::ErrorKind::BrokenPipe`.
        Err(err) if is_broken_pipe_error(&err) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            err.downcast_ref::<Error>()
                .map_or(ExitCode::from(Error::EXIT_FAILURE), |e| e.exit_code())
        }
    }
}

fn run() -> anyhow::Result<()> {
    let args = Cli::parse();

    let store_path = args.path;

    match args.command {
        Command::Put { file } => handle_put(file, store_path)?,
        Command::Get { object_id } => handle_get(object_id, store_path)?,
    }

    Ok(())
}

fn handle_get(object_id: ObjectId, store_path: Option<PathBuf>) -> anyhow::Result<()> {
    let store = ObjectStore::new(store_path.as_ref())?;
    let mut stdout = io::stdout().lock();

    store.get_to(object_id, &mut stdout)?;
    stdout.flush()?;

    Ok(())
}

fn handle_put(
    file: Option<impl AsRef<Path>>,
    store_path: Option<impl AsRef<Path>>,
) -> anyhow::Result<()> {
    let file_path = file.as_ref().map(AsRef::as_ref);

    let store = ObjectStore::new(store_path.as_ref())?;

    let object = match file_path {
        Some(path) => {
            let file =
                File::open(path).with_context(|| format!("failed to open '{}'", path.display()))?;

            store
                .put(file)
                .with_context(|| format!("failed to store '{}'", path.display()))?
        }
        None => {
            if io::stdin().is_terminal() {
                anyhow::bail!("no input file specified and stdin is a terminal");
            }

            store
                .put(io::stdin().lock())
                .context("failed to store object from stdin")?
        }
    };

    eprintln!(
        "Stored {:?} object ({} bytes) from '{}'",
        object.kind(),
        object.size(),
        file_path
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "stdin".to_string())
    );

    println!("{}", object.id());

    Ok(())
}

fn is_broken_pipe_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|io_err| io_err.kind() == io::ErrorKind::BrokenPipe)
    })
}

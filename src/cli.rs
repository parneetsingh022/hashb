use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::object::ObjectId;

#[derive(Parser)]
#[command(version, about)]
pub struct Cli {
    /// Provide a custom storage directory path
    #[arg(long, short, global = true)]
    pub path: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Save a file to the store and output its unique hash.
    Put { file: Option<PathBuf> },

    /// Retrieve an object and write it to stdout.
    Get {
        #[arg(value_name = "OBJECT_ID")]
        object_id: ObjectId,
    },
}

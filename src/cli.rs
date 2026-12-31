//! The command line.

use std::path::PathBuf;

use clap::Parser;

/// A fast, customizable text editor.
#[derive(Clone, Debug, Default, Parser)]
#[command(version, about)]
pub struct Launch {
    /// Files to open
    pub files: Vec<PathBuf>,
    /// Go to this line in the first file
    #[arg(short, long, value_name = "NUMBER")]
    pub line: Option<usize>,
    /// Open a new window instead of using one that is already open
    #[arg(short, long)]
    pub new_window: bool,
    /// Keep settings and sessions in this folder
    #[arg(long, value_name = "FOLDER")]
    pub data_dir: Option<PathBuf>,
    /// Add TextForge to the programs that can open text files, for the current user
    #[arg(long)]
    pub register: bool,
    /// Undo `--register`
    #[arg(long, conflicts_with = "register")]
    pub unregister: bool,
}

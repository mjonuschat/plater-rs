use clap::CommandFactory;
use clap_complete::{Shell, generate};

use crate::args::Args;

pub(super) fn write_completions(shell: Shell) {
    let mut command = Args::command();
    let name = command.get_name().to_owned();
    generate(shell, &mut command, name, &mut std::io::stdout());
}

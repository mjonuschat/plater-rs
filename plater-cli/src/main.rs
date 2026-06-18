fn main() -> std::process::ExitCode {
    match plater_cli::run::run_from_env() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            error.exit_code()
        }
    }
}

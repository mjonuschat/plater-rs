fn main() {
    if let Err(error) = plater_cli::run::run_from_env() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

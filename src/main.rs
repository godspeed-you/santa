//! `santa` executable: management service, distribution server and CLI.

fn main() {
    use clap::Parser;
    let cli = santa::cli::Cli::parse();
    std::process::exit(santa::cli::run(cli));
}

use std::process::ExitCode;

mod bundle;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [arg] if arg == "--version" || arg == "-V" => {
            println!("velarium {}", velarium_core::VERSION);
            ExitCode::SUCCESS
        }
        [] => {
            println!("Velarium (pre-alpha): use --help. Rendering is not yet implemented.");
            ExitCode::SUCCESS
        }
        [arg] if arg == "--help" || arg == "-h" => {
            println!("Usage: velarium [--version | --help]\n\n{}", bundle::USAGE);
            ExitCode::SUCCESS
        }
        [cmd, rest @ ..] if cmd == "bundle" => bundle::run(rest),
        _ => {
            eprintln!("Unsupported arguments; use --help");
            ExitCode::from(2)
        }
    }
}

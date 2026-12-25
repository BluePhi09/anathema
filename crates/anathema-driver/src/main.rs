//! anathema-driver: the Terminal tool, and (`serve`, started by launchd) the service behind it.

#[cfg(unix)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        // the updater runs this on a new copy before trusting it
        Some("--self-check") => 0,
        Some("unpack") if args.len() == 1 => {
            let r = anathema_driver::unpack::child(&mut std::io::stdin().lock(), &mut std::io::stdout().lock());
            i32::from(r.is_err())
        }
        #[cfg(target_os = "macos")]
        Some("serve") if args.len() == 1 => anathema_driver::mac::service(),
        #[cfg(target_os = "macos")]
        Some("notice") if args.len() == 1 => anathema_driver::mac::notice(),
        _ => anathema_driver::cli::run(args),
    };
    std::process::exit(code);
}

#[cfg(not(unix))]
fn main() {
    eprintln!("anathema-driver runs on an installed Anathema.");
    std::process::exit(2);
}

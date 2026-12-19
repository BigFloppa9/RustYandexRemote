#![forbid(unsafe_code)]
mod app;
mod caps;
mod ctx;
mod features;
mod fmt;
mod log;
mod menu;
mod panel;
mod scripts;
mod session_state;
mod ui;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let code = match arg.as_str() {
        "--version" | "-V" => {
            println!("zbot {} ({})", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH);
            0
        }
        "--selftest" => app::selftest(),
        _ => match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt.block_on(app::run()),
            Err(e) => {
                eprintln!("runtime: {e}");
                1
            }
        },
    };
    std::process::exit(code);
}

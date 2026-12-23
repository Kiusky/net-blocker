#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod i18n;
mod layout;
mod model;
mod owl_anim;
mod rules;
#[cfg(windows)]
mod enumerate;
#[cfg(windows)]
mod gui;
#[cfg(windows)]
mod system;

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--service") {
        std::process::exit(system::run_service());
    }
    if let Some(pos) = args.iter().position(|a| a == "--apply-request") {
        // Ajudante elevado: --apply-request <pedido.json> <resultado.json>
        let request = args.get(pos + 1).map(std::path::PathBuf::from);
        let result = args.get(pos + 2).map(std::path::PathBuf::from);
        match (request, result) {
            (Some(req), Some(res)) => std::process::exit(system::run_helper(&req, &res)),
            _ => std::process::exit(2),
        }
    }
    gui::run();
}

#[cfg(not(windows))]
fn main() {}

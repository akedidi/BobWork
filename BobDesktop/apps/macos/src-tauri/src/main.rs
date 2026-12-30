// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if bob_work_lib::packs::cli::is_pack_cli_invocation() {
        std::process::exit(bob_work_lib::packs::cli::run());
    }
    bob_work_lib::run()
}

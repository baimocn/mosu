//! Mosu pure-Rust native desktop GUI entrypoint (Iced 0.14).

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() -> iced::Result {
    mosu_gui::run()
}

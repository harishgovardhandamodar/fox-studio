// Prevent a console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `--palette` (GNOME Super+Space binding) just launches the window;
    // the frontend opens the command palette on Ctrl+Space / button.
    fox_ui_lib::run()
}

// Prevents an extra console window on Windows in release. Do NOT remove.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        return be_mail_lib::run_mcp_bridge();
    }
    be_mail_lib::run()
}

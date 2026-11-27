#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    sys_monitor_lib::run()
}

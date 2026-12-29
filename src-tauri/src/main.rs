#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    if lite_db_studio_lib::maybe_run_internal_updater() {
        return;
    }
    lite_db_studio_lib::run()
}

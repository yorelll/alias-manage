// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod headless_uninstall;

fn main() {
    // The installed GUI binary doubles as the non-interactive installer
    // uninstall helper. Dispatch before Tauri starts so no window or WebView is
    // created; every invocation without a leading `--uninstall` keeps the
    // normal GUI behavior.
    if headless_uninstall::is_uninstall_invocation(std::env::args_os().skip(1)) {
        std::process::exit(headless_uninstall::main_from_env());
    }

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::startup_status,
            commands::list_aliases,
            commands::search_aliases,
            commands::tag_counts,
            commands::preview_alias,
            commands::create_alias,
            commands::update_alias,
            commands::set_alias_enabled,
            commands::delete_alias,
            commands::doctor_status,
            commands::generated_preview,
            commands::reload_command,
            commands::sync_aliases,
            commands::shell_status,
            commands::shell_startup_state,
            commands::shell_set_enabled,
            commands::shell_set_shell_enabled,
            commands::shell_dismiss_detected,
            commands::shell_setup_plan,
            commands::shell_setup_apply,
            commands::shell_setup_skip,
            commands::preflight_alias_shells,
            commands::shell_install,
            commands::shell_loader_plan,
            commands::shell_loader_apply,
            commands::import_preview,
            commands::import_confirm,
            commands::import_preview_content,
            commands::import_confirm_content,
            commands::import_pick_file,
            commands::config_get,
            commands::config_save,
            commands::open_config_dir,
            commands::export_aliases,
            commands::uninstall_preview,
            commands::uninstall_confirm,
            commands::overridden_definitions,
            commands::scan_overrides,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

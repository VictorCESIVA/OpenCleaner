//! OpenCleaner — De l'air pour votre PC.
//!
//! Native desktop GUI powered by Tauri 2 + React, backed by `opencleaner-core`
//! and `opencleaner-plugins`. All destructive work is delegated to guarded
//! plugins and the encrypted backup manager; the UI never deletes on its own.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app_icons;
mod app_update;
mod backend;
mod commands;
mod settings;
mod system;

use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--scheduled-run") {
        std::process::exit(run_scheduled_mode());
    }
    if let Some(index) = args.iter().position(|arg| arg == "--apply-update") {
        let Some(staging) = args.get(index + 1) else {
            eprintln!("--apply-update nécessite le dossier extrait");
            std::process::exit(2);
        };
        match app_update::launch_install(std::path::Path::new(staging)) {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("Mise à jour impossible : {error}");
                std::process::exit(2);
            }
        }
    }

    let backend = Arc::new(backend::AppBackend::new());

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(backend)
        .invoke_handler(tauri::generate_handler![
            commands::get_app_bootstrap,
            commands::run_recovery,
            commands::get_preferences,
            commands::save_preferences,
            commands::cancel_operation,
            commands::reveal_in_explorer,
            commands::get_system_drive_info,
            commands::smart_analyze,
            commands::smart_clean,
            commands::list_plugins,
            commands::get_clean_options,
            commands::set_clean_options,
            commands::detailed_analyze,
            commands::detailed_clean,
            commands::export_scan_report,
            commands::health_quick_snapshot,
            commands::health_full_analyze,
            commands::health_export,
            commands::empty_recycle_bin,
            commands::flush_dns,
            commands::list_drives_info,
            commands::disk_scan,
            commands::compute_treemap,
            commands::duplicates_scan,
            commands::duplicates_clean,
            commands::privacy_scan,
            commands::privacy_clean,
            commands::startup_list,
            commands::startup_set_enabled,
            commands::installed_programs_list,
            commands::uninstall_program,
            commands::winget_check,
            commands::winget_upgrade,
            commands::app_update_check,
            commands::app_update_download,
            commands::app_update_install,
            commands::shred_files,
            commands::backup_inventory,
            commands::backup_restore,
            commands::backup_delete,
            commands::backup_get_recovery_code,
            commands::backup_recover_key,
            commands::exclusions_list,
            commands::exclusions_add,
            commands::exclusions_remove,
            commands::schedule_save,
        ])
        .run(tauri::generate_context!())
        .expect("Erreur au démarrage de l'interface OpenCleaner");
}

/// Headless mode started by the Windows scheduled task. It never opens a
/// window and returns a process exit code (0 = all plugins succeeded).
fn run_scheduled_mode() -> i32 {
    use opencleaner_contracts::CancellationToken;
    use opencleaner_core::scheduler::SchedulerService;
    use opencleaner_core::transactions::{init_manager, TransactionManager};
    use opencleaner_core::{BackupManager, FileGuardian};

    init_manager(Arc::new(TransactionManager::new(None)));
    opencleaner_core::security::exclusions::load(None);

    let mut config = SchedulerService::load_config(None);
    if let Some(index) = std::env::args().position(|arg| arg == "--plugins") {
        if let Some(value) = std::env::args().nth(index + 1) {
            config.plugin_ids = value
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect();
        }
    }

    let backups: Arc<dyn opencleaner_contracts::BackupManager> =
        match BackupManager::new(None, None) {
            Ok(manager) => Arc::new(manager),
            Err(error) => {
                eprintln!("Sauvegardes indisponibles : {error}");
                return 2;
            }
        };
    let guardian: Arc<dyn opencleaner_core::security::FileGuardianTrait> =
        Arc::new(FileGuardian::new(backups.clone()));

    // Same 25-minute cap as the C# background mode.
    let ct = CancellationToken::new();
    let timeout = ct.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(25 * 60));
        timeout.cancel();
    });

    let report =
        opencleaner_plugins::scheduled_run::run_scheduled_cleanup(&config, backups, guardian, ct);
    for problem in &report.problems {
        eprintln!("{problem}");
    }
    report.exit_code()
}

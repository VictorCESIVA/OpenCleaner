//! Point d'entrée de l'interface en ligne de commande OpenCleaner.

mod cli;
mod commands;

use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use opencleaner_core::transactions::{init_manager, TransactionManager};

use cli::{Cli, Command};

fn run() -> Result<()> {
    // Le gestionnaire de transactions est un singleton (OnceLock) : une seule
    // initialisation suffit pour toutes les commandes.
    init_manager(Arc::new(TransactionManager::new(None)));
    // Tous les points d'entrée (analyse, nettoyage, vérification) partagent la
    // même politique d'exclusion, y compris les fichiers C# 1.x.
    opencleaner_core::security::exclusions::load(None);

    let cli = Cli::parse();
    match cli.command {
        Command::Analyze {
            category,
            plugin,
            format,
            root,
        } => commands::cmd_analyze(
            category.as_deref(),
            plugin.as_deref(),
            format,
            root.as_deref(),
        ),
        Command::Clean {
            plugin,
            file,
            no_backup,
        } => commands::cmd_clean(&plugin, &file, no_backup),
        Command::Backup { action } => commands::cmd_backup(action),
        Command::Health { format } => commands::cmd_health(format),
        Command::Duplicates { root, min_size } => commands::cmd_duplicates(&root, min_size),
        Command::Exclusions { action } => commands::cmd_exclusions(action),
        Command::SmartClean { dry_run } => commands::cmd_smart_clean(dry_run),
        Command::ScheduledRun => commands::cmd_scheduled_run(),
        Command::Recovery { apply } => commands::cmd_recovery(apply),
        Command::Tools { action } => commands::cmd_tools(action),
    }
}

fn main() {
    // RUST_LOG est respecté ; « warn » par défaut pour ne pas polluer la sortie.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    if let Err(error) = run() {
        eprintln!("Erreur : {error:#}");
        std::process::exit(1);
    }
}

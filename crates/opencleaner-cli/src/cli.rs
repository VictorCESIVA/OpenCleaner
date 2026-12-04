//! Définitions de la ligne de commande (clap, dérivées).
//!
//! Le français est la langue source : les textes d'aide et les messages
//! utilisateur sont rédigés en français.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

/// OpenCleaner — de l'air pour votre PC (interface en ligne de commande).
#[derive(Debug, Parser)]
#[command(
    name = "opencleaner",
    version,
    about = "OpenCleaner — analyse et nettoyage sans interface graphique",
    long_about = "Interface en ligne de commande du port Rust d'OpenCleaner.\n\
                  Toutes les suppressions passent par le FileGuardian et, sauf \
                  désactivation explicite et sécurisée, par une sauvegarde chiffrée."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

/// Ensemble des commandes disponibles.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Analyse en lecture seule des éléments nettoyables.
    Analyze {
        /// Famille de plugins (System, Browser, Applications, Registry, Advanced).
        #[arg(long, value_name = "ID")]
        category: Option<String>,
        /// Identifiant d'un plugin précis (ex. system.temp).
        #[arg(long, value_name = "ID")]
        plugin: Option<String>,
        /// Format de sortie.
        #[arg(long, value_enum, default_value = "table")]
        format: OutputFormat,
        /// Ne montrer que les éléments situés sous ce chemin.
        #[arg(long, value_name = "CHEMIN")]
        root: Option<PathBuf>,
    },

    /// Nettoie les éléments d'un plugin (sauvegarde activée par défaut).
    Clean {
        /// Identifiant du plugin à exécuter.
        #[arg(long, value_name = "ID", required = true)]
        plugin: String,
        /// Fichiers à nettoyer (répétable, plusieurs valeurs possibles).
        /// Sans cette option, tous les éléments analysés sont sélectionnés.
        #[arg(long, value_name = "CHEMIN", num_args = 1.., action = clap::ArgAction::Append)]
        file: Vec<PathBuf>,
        /// Suppression définitive (uniquement si le gardien le permet).
        #[arg(long)]
        no_backup: bool,
    },

    /// Gestion des sauvegardes chiffrées.
    Backup {
        #[command(subcommand)]
        action: BackupCommand,
    },

    /// Score de santé du PC et constats expliqués.
    Health {
        #[arg(long, value_enum, default_value = "table")]
        format: OutputFormat,
    },

    /// Recherche de doublons (lecture seule, regroupement par taille puis SHA-256).
    Duplicates {
        /// Racine à analyser.
        root: PathBuf,
        /// Taille minimale en octets (0 par défaut).
        #[arg(long, value_name = "OCTETS", default_value_t = 0)]
        min_size: i64,
    },

    /// Exclusions de nettoyage (chemins absolus, sans jokers).
    Exclusions {
        #[command(subcommand)]
        action: ExclusionCommand,
    },

    /// Nettoyage intelligent : analyse rapide puis nettoyage des éléments sûrs.
    #[command(name = "smart-clean")]
    SmartClean {
        /// Afficher le résultat de l'analyse sans rien supprimer.
        #[arg(long)]
        dry_run: bool,
    },

    /// Exécution sans interface utilisée par le Planificateur Windows.
    #[command(name = "scheduled-run", hide = true)]
    ScheduledRun,

    /// Transactions inachevées et reprise des sauvegardes.
    Recovery {
        /// Restaurer les transactions inachevées au lieu de seulement les lister.
        #[arg(long)]
        apply: bool,
    },

    /// Outils complémentaires (treemap, winget, démarrage).
    Tools {
        #[command(subcommand)]
        action: ToolCommand,
    },
}

/// Format de sortie des rapports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Json,
    Table,
}

/// Sous-commandes de `backup`.
#[derive(Debug, Subcommand)]
pub enum BackupCommand {
    /// Crée une sauvegarde chiffrée d'un fichier.
    Create { path: PathBuf },
    /// Liste les sauvegardes existantes.
    List,
    /// Restaure une sauvegarde (remplace le fichier actuel).
    Restore { id: String },
    /// Supprime définitivement une sauvegarde.
    Delete { id: String },
    /// Affiche (ou crée) le code de récupération de la clé.
    #[command(name = "recovery-code")]
    RecoveryCode,
    /// Récupère la clé de sauvegarde à partir d'un code.
    Recover { code: String },
}

/// Sous-commandes de `exclusions`.
#[derive(Debug, Subcommand)]
pub enum ExclusionCommand {
    /// Liste les exclusions enregistrées.
    List,
    /// Ajoute un chemin aux exclusions.
    Add { path: PathBuf },
    /// Retire un chemin des exclusions.
    Remove { path: PathBuf },
}

/// Sous-commandes de `tools`.
#[derive(Debug, Subcommand)]
pub enum ToolCommand {
    /// Carte d'espace disque (vue textuelle de substitut).
    Treemap { root: PathBuf },
    /// Liste des mises à jour winget disponibles.
    #[command(name = "winget-list")]
    WingetList,
    /// Liste des éléments de démarrage.
    #[command(name = "startup-list")]
    StartupList,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_analyze_with_all_options() {
        let cli = Cli::try_parse_from([
            "opencleaner",
            "analyze",
            "--category",
            "System",
            "--plugin",
            "system.temp",
            "--format",
            "json",
            "--root",
            r"C:\Temp",
        ])
        .expect("analyze doit être accepté");

        match cli.command {
            Command::Analyze {
                category,
                plugin,
                format,
                root,
            } => {
                assert_eq!(category.as_deref(), Some("System"));
                assert_eq!(plugin.as_deref(), Some("system.temp"));
                assert_eq!(format, OutputFormat::Json);
                assert_eq!(root.expect("racine").to_string_lossy(), r"C:\Temp");
            }
            other => panic!("commande inattendue : {other:?}"),
        }
    }

    #[test]
    fn parse_clean_requires_plugin_and_collects_files() {
        assert!(Cli::try_parse_from(["opencleaner", "clean"]).is_err());

        let cli = Cli::try_parse_from([
            "opencleaner",
            "clean",
            "--plugin",
            "system.temp",
            "--no-backup",
            "--file",
            r"C:\T\a.log",
            r"C:\T\b.log",
        ])
        .expect("clean doit être accepté");

        match cli.command {
            Command::Clean {
                plugin,
                file,
                no_backup,
            } => {
                assert_eq!(plugin, "system.temp");
                assert!(no_backup);
                assert_eq!(file.len(), 2);
            }
            other => panic!("commande inattendue : {other:?}"),
        }
    }

    #[test]
    fn parse_backup_and_exclusions_subcommands() {
        let cli = Cli::try_parse_from(["opencleaner", "backup", "recovery-code"])
            .expect("backup recovery-code doit être accepté");
        assert!(matches!(
            cli.command,
            Command::Backup {
                action: BackupCommand::RecoveryCode
            }
        ));

        let cli = Cli::try_parse_from(["opencleaner", "exclusions", "add", r"C:\Data\Prive"])
            .expect("exclusions add doit être accepté");
        assert!(matches!(
            cli.command,
            Command::Exclusions {
                action: ExclusionCommand::Add { .. }
            }
        ));
    }

    #[test]
    fn parse_recovery_and_scheduled_run() {
        let cli = Cli::try_parse_from(["opencleaner", "recovery", "--apply"]).unwrap();
        assert!(matches!(cli.command, Command::Recovery { apply: true }));
        let cli = Cli::try_parse_from(["opencleaner", "scheduled-run"]).unwrap();
        assert!(matches!(cli.command, Command::ScheduledRun));
    }

    #[test]
    fn parse_smart_clean_and_duplicates() {
        let cli = Cli::try_parse_from(["opencleaner", "smart-clean", "--dry-run"])
            .expect("smart-clean doit être accepté");
        assert!(matches!(cli.command, Command::SmartClean { dry_run: true }));

        let cli = Cli::try_parse_from([
            "opencleaner",
            "duplicates",
            r"C:\Photos",
            "--min-size",
            "1048576",
        ])
        .expect("duplicates doit être accepté");
        match cli.command {
            Command::Duplicates { root, min_size } => {
                assert_eq!(root.to_string_lossy(), r"C:\Photos");
                assert_eq!(min_size, 1_048_576);
            }
            other => panic!("commande inattendue : {other:?}"),
        }
    }
}

//! Implémentation des commandes.
//!
//! Les API stables (sauvegardes, gardien, transactions, exclusions, hachage,
//! formatage de taille) sont appelées directement. Les fonctions optionnelles
//! encore en cours d'écriture par les autres crates (`health`,
//! `SmartCleanService`, outils Windows) sont derrière de petits adaptateurs
//! autonomes : ils ne référencent aucun nom incertain et affichent un message
//! explicite plutôt que de casser la compilation.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};

use opencleaner_contracts::size::format as format_size;
use opencleaner_contracts::{
    BackupManager as BackupManagerTrait, CancellationToken, CleanableItem, CleanerPlugin,
    PluginCategory,
};
use opencleaner_core::security::exclusions;
use opencleaner_core::security::FileGuardianTrait;
use opencleaner_core::transactions::{
    create_backup_enabled, futures_block_on, CleanupTransactionScope,
};
use opencleaner_core::{BackupManager, FileGuardian};
use opencleaner_plugins::PluginRegistry;

use crate::cli::{BackupCommand, ExclusionCommand, OutputFormat, ToolCommand};

/// Construit le gestionnaire de sauvegardes partagé (contrat `BackupManager`).
fn shared_backups() -> Result<Arc<dyn BackupManagerTrait>> {
    let manager =
        BackupManager::new(None, None).map_err(|e| anyhow!("sauvegardes indisponibles : {e}"))?;
    Ok(Arc::new(manager))
}

/// Liste des plugins enregistrés, sous forme de pointeurs partagés.
///
/// Adaptateur volontairement petit : il ne suppose que les méthodes `ids()`
/// et `by_id()` documentées par le registre (le type exact de `plugins()`
/// n'a donc pas besoin d'être connu ici).
fn registered_plugins(registry: &PluginRegistry) -> Vec<Arc<dyn CleanerPlugin>> {
    registry
        .ids()
        .into_iter()
        .filter_map(|id| registry.by_id(&id))
        .collect()
}

/// Retrouve un plugin par identifiant.
fn find_plugin<'a>(registry: &'a PluginRegistry, id: &str) -> Result<Arc<dyn CleanerPlugin>> {
    registry.by_id(id).ok_or_else(|| {
        let ids: Vec<String> = registry.ids().into_iter().map(|s| s.to_string()).collect();
        anyhow!(
            "plugin « {id} » introuvable. Identifiants disponibles : {}",
            ids.join(", ")
        )
    })
}

/// Construit le registre complet (sauvegardes + gardien partagés).
fn build_registry() -> Result<(Arc<dyn BackupManagerTrait>, PluginRegistry)> {
    let backups = shared_backups()?;
    let guardian: Arc<dyn FileGuardianTrait> = Arc::new(FileGuardian::new(backups.clone()));
    let registry = PluginRegistry::new(guardian);
    Ok((backups, registry))
}

/// Convertit l'identifiant de famille saisi (français ou anglais) en catégorie.
fn parse_category(raw: &str) -> Result<PluginCategory> {
    let r = raw.trim().to_ascii_lowercase();
    let found = match r.as_str() {
        "system" | "système" | "systeme" => PluginCategory::System,
        "browser" | "navigateurs" | "navigateur" => PluginCategory::Browser,
        "applications" | "application" => PluginCategory::Applications,
        "registry" | "registre" => PluginCategory::Registry,
        "advanced" | "avancé" | "avance" => PluginCategory::Advanced,
        _ => bail!(
            "famille inconnue « {raw} ». Valeurs : System, Browser, Applications, Registry, Advanced"
        ),
    };
    Ok(found)
}

/// Coupe une chaîne pour l'affichage en colonnes.
fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_owned();
    }
    let head: String = value.chars().take(max.saturating_sub(1)).collect();
    format!("{head}…")
}

// -------------------------------------------------------------------------
// analyze
// -------------------------------------------------------------------------

pub fn cmd_analyze(
    category: Option<&str>,
    plugin: Option<&str>,
    format: OutputFormat,
    root: Option<&Path>,
) -> Result<()> {
    let (_backups, registry) = build_registry()?;
    let wanted_category = category.map(parse_category).transpose()?;

    let selected: Vec<Arc<dyn CleanerPlugin>> = if let Some(id) = plugin {
        vec![find_plugin(&registry, id)?]
    } else {
        registered_plugins(&registry)
            .into_iter()
            .filter(|p| match wanted_category {
                Some(cat) => p.category() == cat,
                None => true,
            })
            .collect()
    };

    let ct = CancellationToken::new();
    let mut items = Vec::<CleanableItem>::new();
    for p in &selected {
        if !p.is_available() {
            eprintln!(
                "Avertissement : le plugin « {} » n'est pas disponible.",
                p.id()
            );
            continue;
        }
        match futures_block_on(p.analyze(None, ct.clone())) {
            Ok(mut found) => items.append(&mut found),
            Err(e) => eprintln!("Avertissement : analyse de « {} » impossible : {e}", p.id()),
        }
    }

    if let Some(root) = root {
        let prefix = root.to_string_lossy().to_ascii_lowercase();
        items.retain(|item| item.path.to_ascii_lowercase().starts_with(&prefix));
    }
    // Read-only analysis applies the same user exclusions and system
    // protections as the guardian and the GUI.
    items.retain(|item| {
        !exclusions::is_excluded(&item.path)
            && !opencleaner_core::security::path_safety::is_critical(&item.path)
    });

    match format {
        OutputFormat::Json => print_items_json(&items)?,
        OutputFormat::Table => print_items_table(&items),
    }
    Ok(())
}

fn print_items_table(items: &[CleanableItem]) {
    if items.is_empty() {
        println!("Aucun élément nettoyable trouvé.");
        return;
    }
    println!(
        "{:<36} {:<44} {:>12} {:<12} {}",
        "ID", "Chemin", "Taille", "Risque", "Description"
    );
    println!("{}", "-".repeat(120));
    for item in items {
        println!(
            "{:<36} {:<44} {:>12} {:<12} {}",
            truncate(&item.id, 34),
            truncate(&item.path, 42),
            format_size(item.size),
            item.risk_level.label_fr(),
            truncate(&item.description, 40),
        );
    }
    println!("{}", "-".repeat(120));
    let total: i64 = items.iter().map(|i| i.size).sum();
    println!(
        "{} élément(s), {} au total.",
        items.len(),
        format_size(total)
    );
}

fn print_items_json(items: &[CleanableItem]) -> Result<()> {
    let rows: Vec<serde_json::Value> = items
        .iter()
        .map(|item| {
            serde_json::json!({
                "id": item.id,
                "path": item.path,
                "size": item.size,
                "size_human": format_size(item.size),
                "risk_level": item.risk_level.as_str(),
                "risk_label": item.risk_level.label_fr(),
                "description": item.description,
                "plugin": item.parent_plugin_id,
            })
        })
        .collect();
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}

// -------------------------------------------------------------------------
// clean
// -------------------------------------------------------------------------

/// Demande une confirmation simple sur l'entrée standard.
fn confirm(prompt: &str) -> bool {
    print!("{prompt} [o/N] : ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    if io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    match line.trim().to_ascii_lowercase().as_str() {
        "o" | "oui" | "y" | "yes" => true,
        _ => false,
    }
}

/// Indique si deux chemins désignent le même élément (comparaison texte simple).
fn same_path(a: &Path, b: &str) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(b)
}

pub fn cmd_clean(plugin_id: &str, files: &[PathBuf], no_backup: bool) -> Result<()> {
    let (backups, registry) = build_registry()?;
    let plugin = find_plugin(&registry, plugin_id)?;

    let ct = CancellationToken::new();
    let analyzed = futures_block_on(plugin.analyze(None, ct.clone()))
        .map_err(|e| anyhow!("analyse de « {plugin_id} » impossible : {e}"))?;

    let selected: Vec<CleanableItem> = if files.is_empty() {
        analyzed
    } else {
        analyzed
            .into_iter()
            .filter(|item| files.iter().any(|f| same_path(f, &item.path)))
            .collect()
    };

    if selected.is_empty() {
        println!("Aucun élément à nettoyer (vérifiez les chemins demandés).");
        return Ok(());
    }

    let total: i64 = selected.iter().map(|i| i.size).sum();
    println!("Récapitulatif du nettoyage — plugin « {} »", plugin.name());
    println!("  Éléments sélectionnés : {}", selected.len());
    println!("  Espace concerné       : {}", format_size(total));
    println!(
        "  Mode                  : {}",
        if no_backup {
            "suppression définitive (sans sauvegarde)"
        } else {
            "sauvegarde chiffrée avant suppression"
        }
    );
    for item in &selected {
        println!("    - {} ({})", item.path, format_size(item.size));
    }

    if !confirm("Confirmer le nettoyage ?") {
        println!("Nettoyage annulé.");
        return Ok(());
    }

    // La sauvegarde est imposée par les plugins. Le seul moyen sûr de la
    // désactiver est un CleanupTransactionScope(create_backup = false) que le
    // gardien respecte (FileGuardian applique create_backup_enabled()).
    let create_backup = !no_backup;
    let scope = CleanupTransactionScope::begin(create_backup)
        .map_err(|e| anyhow!("impossible d'ouvrir la transaction de nettoyage : {e}"))?;

    if no_backup && create_backup_enabled() {
        // Le gardien n'a pas pris en compte la portée : on refuse la
        // suppression définitive plutôt que de contourner la sécurité.
        drop(scope);
        eprintln!(
            "AVERTISSEMENT : suppression définitive refusée par le chemin protégé — \
             le gardien n'applique pas la désactivation de la sauvegarde. \
             Aucun fichier n'a été supprimé."
        );
        std::process::exit(3);
    }
    if no_backup {
        eprintln!(
            "AVERTISSEMENT : sauvegarde désactivée — la suppression sera définitive \
             (hors Corbeille) et non réversible."
        );
    }

    let outcome =
        futures_block_on(plugin.clean(&selected, backups.as_ref(), None, CancellationToken::new()));

    match outcome {
        Ok(operation) if operation.success => {
            scope
                .commit()
                .map_err(|e| anyhow!("transaction non validée : {e}"))?;
            println!(
                "Nettoyage terminé : {} (transaction {})",
                operation.message, operation.transaction_id
            );
            if let Some(bytes) = operation.bytes_recovered {
                println!("Espace récupéré : {}", format_size(bytes));
            }
            if let Some(id) = operation.backup_id {
                println!("Sauvegarde associée : {id}");
            }
            Ok(())
        }
        Ok(operation) => {
            let message = operation.message;
            let _ = scope.rollback(backups.as_ref());
            bail!("échec du nettoyage : {message}");
        }
        Err(e) => {
            let _ = scope.rollback(backups.as_ref());
            bail!("échec du nettoyage : {e}");
        }
    }
}

// -------------------------------------------------------------------------
// backup
// -------------------------------------------------------------------------

pub fn cmd_backup(action: BackupCommand) -> Result<()> {
    let backups = shared_backups()?;
    let ct = CancellationToken::new();

    match action {
        BackupCommand::Create { path } => {
            let info = futures_block_on(backups.create_backup(&path.to_string_lossy(), ct))
                .map_err(|e| anyhow!("création de sauvegarde impossible : {e}"))?;
            println!("Sauvegarde créée : {}", info.backup_id);
            println!("  Fichier d'origine : {}", info.original_path);
            println!("  Fichier chiffré   : {}", info.backup_path);
            println!("  Taille            : {}", format_size(info.size));
        }
        BackupCommand::List => {
            let list = futures_block_on(backups.get_all_backups())
                .map_err(|e| anyhow!("lecture des sauvegardes impossible : {e}"))?;
            if list.is_empty() {
                println!("Aucune sauvegarde enregistrée.");
            } else {
                println!(
                    "{:<34} {:<20} {:>12}  {}",
                    "ID", "Créée le", "Taille", "Fichier d'origine"
                );
                println!("{}", "-".repeat(110));
                for backup in list {
                    println!(
                        "{:<34} {:<20} {:>12}  {}",
                        backup.backup_id,
                        backup.created_at.format("%Y-%m-%d %H:%M"),
                        format_size(backup.size),
                        truncate(&backup.original_path, 44),
                    );
                }
            }
        }
        BackupCommand::Restore { id } => {
            let ok = futures_block_on(backups.restore(&id, ct))
                .map_err(|e| anyhow!("restauration impossible : {e}"))?;
            if ok {
                println!("Sauvegarde « {id} » restaurée.");
            } else {
                bail!("sauvegarde « {id} » introuvable ou restauration refusée");
            }
        }
        BackupCommand::Delete { id } => {
            let ok = futures_block_on(backups.delete_backup(&id, ct))
                .map_err(|e| anyhow!("suppression de sauvegarde impossible : {e}"))?;
            if ok {
                println!("Sauvegarde « {id} » supprimée.");
            } else {
                bail!("sauvegarde « {id} » introuvable");
            }
        }
        BackupCommand::RecoveryCode => {
            let code = futures_block_on(backups.ensure_recovery_code(ct))
                .map_err(|e| anyhow!("code de récupération indisponible : {e}"))?;
            match code {
                Some(code) => {
                    println!("Code de récupération : {code}");
                    println!(
                        "Conservez-le hors de portée : il permet de recréer la clé de sauvegarde."
                    );
                }
                None => println!("Aucun code de récupération n'est défini pour le moment."),
            }
        }
        BackupCommand::Recover { code } => {
            let ok = futures_block_on(backups.recover_key(&code, ct))
                .map_err(|e| anyhow!("récupération de clé impossible : {e}"))?;
            if ok {
                println!("Clé de sauvegarde récupérée.");
            } else {
                bail!("code de récupération invalide");
            }
        }
    }
    Ok(())
}

// -------------------------------------------------------------------------
// exclusions
// -------------------------------------------------------------------------

pub fn cmd_exclusions(action: ExclusionCommand) -> Result<()> {
    exclusions::load(None);
    match action {
        ExclusionCommand::List => {
            let paths = exclusions::paths();
            if paths.is_empty() {
                println!("Aucune exclusion enregistrée.");
            } else {
                println!("Exclusions ({}):", paths.len());
                for path in paths {
                    println!("  - {path}");
                }
            }
        }
        ExclusionCommand::Add { path } => {
            let added = exclusions::add(&path.to_string_lossy());
            if added {
                println!("Exclusion ajoutée : {}", path.display());
            } else {
                bail!("ajout impossible (chemin invalide, doublon ou liste pleine)");
            }
        }
        ExclusionCommand::Remove { path } => {
            let removed = exclusions::remove(&path.to_string_lossy());
            if removed {
                println!("Exclusion retirée : {}", path.display());
            } else {
                bail!("exclusion introuvable : {}", path.display());
            }
        }
    }
    Ok(())
}

// -------------------------------------------------------------------------
// duplicates (lecture seule)
// -------------------------------------------------------------------------

fn collect_files(root: &Path, out: &mut Vec<(PathBuf, u64)>) {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!(
                "Avertissement : impossibilité de lire « {} » : {e}",
                root.display()
            );
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            continue; // les liens ne sont jamais proposés
        }
        if meta.is_dir() {
            collect_files(&path, out);
        } else if meta.is_file() {
            out.push((path, meta.len()));
        }
    }
}

pub fn cmd_duplicates(root: &Path, min_size: i64) -> Result<()> {
    if !root.is_dir() {
        bail!("racine introuvable ou non répertoire : {}", root.display());
    }

    let min = min_size.max(0) as u64;
    let mut files = Vec::new();
    collect_files(root, &mut files);

    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for (path, size) in files {
        if size >= min {
            by_size.entry(size).or_default().push(path);
        }
    }

    let mut groups: usize = 0;
    let mut redundant: usize = 0;
    for (size, candidates) in by_size {
        if candidates.len() < 2 {
            continue;
        }
        let mut by_hash: HashMap<String, Vec<String>> = HashMap::new();
        for path in candidates {
            let text = path.to_string_lossy().into_owned();
            match opencleaner_core::compute_hash(&text) {
                Ok(hash) => by_hash.entry(hash).or_default().push(text),
                Err(e) => eprintln!("Avertissement : hachage de « {text} » impossible : {e}"),
            }
        }
        for (hash, paths) in by_hash {
            if paths.len() < 2 {
                continue;
            }
            groups += 1;
            redundant += paths.len() - 1;
            println!(
                "Groupe {groups} — {} fichier(s) identiques, {} chacun",
                paths.len(),
                format_size(size as i64)
            );
            println!("  SHA-256 : {hash}");
            for path in paths {
                println!("    {path}");
            }
        }
    }

    if groups == 0 {
        println!("Aucun doublon trouvé sous « {} ».", root.display());
    } else {
        println!(
            "{groups} groupe(s), {redundant} copie(s) redondante(s). Analyse en lecture seule."
        );
    }
    Ok(())
}

// -------------------------------------------------------------------------
// health — évaluation locale autonome
// -------------------------------------------------------------------------

/// `opencleaner_core::health` n'étant pas encore exposé par cette build, on
/// produit une évaluation locale à partir des signaux disponibles, sans donnée
/// personnelle. Dès que le module dédié sera disponible, cette fonction pourra
/// être remplacée sans toucher au reste de l'interface.
pub fn cmd_health(format: OutputFormat) -> Result<()> {
    use opencleaner_core::health::{
        evaluate_health, CacheSnapshot, HealthCheckService, RecycleBinLike, StartupItemLike,
        SystemInfoLike,
    };
    use opencleaner_core::tools::{RecycleBinService, StartupItemService, SystemInfoService};

    exclusions::load(None);
    let info = SystemInfoService::get();
    let recycle = RecycleBinService::query();
    let startup = StartupItemService::get_items();
    let startup_like: Vec<StartupItemLike> = startup
        .iter()
        .map(|item| StartupItemLike {
            is_enabled: item.is_enabled,
        })
        .collect();
    let system = SystemInfoLike {
        disks: info
            .disks
            .iter()
            .map(|disk| {
                opencleaner_core::health::HealthDisk::new(
                    disk.name.clone(),
                    disk.total_bytes,
                    disk.free_bytes,
                )
            })
            .collect(),
        total_memory_bytes: info.total_memory_bytes,
        available_memory_bytes: info.available_memory_bytes,
        uptime: info.uptime,
    };
    let metrics = HealthCheckService::collect_with(
        &CacheSnapshot::EMPTY,
        Some(system),
        Some(RecycleBinLike {
            item_count: recycle.item_count,
            size_bytes: recycle.size_bytes,
        }),
        Some(&startup_like),
        None,
    );
    let report = evaluate_health(&metrics);

    match format {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        OutputFormat::Table => {
            println!("Évaluation de la santé du PC");
            println!(
                "  Score : {}/{} ({}) · {} récupérables",
                report.score,
                report.max_score,
                report.grade,
                format_size(report.reclaimable_bytes)
            );
            for section in &report.sections {
                println!(
                    "  {:<24} {}/{}",
                    section.title, section.score, section.max_score
                );
                for finding in &section.findings {
                    println!(
                        "    - [{:?}] {} : {}",
                        finding.severity, finding.title, finding.detail
                    );
                }
            }
            if report.findings.is_empty() {
                println!("  Aucun constat.");
            }
        }
    }
    Ok(())
}

// -------------------------------------------------------------------------
// smart-clean — analyse rapide locale + nettoyage des éléments sûrs
// -------------------------------------------------------------------------

/// `SmartCleanService` n'étant pas encore exposé par cette build, on reproduit
/// son contrat avec les API confirmées : analyse rapide de tous les plugins,
/// sélection des éléments de risque « Faible », puis nettoyage sauvegardé.
pub fn cmd_smart_clean(dry_run: bool) -> Result<()> {
    use opencleaner_core::SmartCleanService;

    let (backups, registry) = build_registry()?;
    let quick_ids = ["system.temp", "system.thumbnailcache", "browser.chrome"];
    let plugins: Vec<Arc<dyn CleanerPlugin>> = registered_plugins(&registry)
        .into_iter()
        .filter(|plugin| quick_ids.contains(&plugin.id()))
        .collect();
    let service = SmartCleanService::new(backups.clone());
    let ct = CancellationToken::new();

    println!("Analyse rapide en cours…");
    let scans = futures_block_on(service.quick_scan(&plugins, ct.clone()));
    let mut found = 0usize;
    let mut total = 0i64;
    for scan in &scans {
        if let Some(error) = &scan.error {
            eprintln!("Avertissement : « {} » : {error}", scan.plugin_name);
            continue;
        }
        found += scan.items.len();
        total += scan.total_size;
        if !scan.items.is_empty() {
            println!(
                "  {} : {} élément(s) sûr(s), {}",
                scan.plugin_name,
                scan.items.len(),
                format_size(scan.total_size)
            );
        }
    }
    println!(
        "Analyse rapide : {found} élément(s) sûr(s), {} au total.",
        format_size(total)
    );

    if dry_run {
        println!("Simulation (--dry-run) : aucun fichier supprimé.");
        return Ok(());
    }
    if found == 0 {
        println!("Rien à nettoyer.");
        return Ok(());
    }
    if !confirm("Lancer le nettoyage intelligent des éléments sûrs ?") {
        println!("Nettoyage annulé.");
        return Ok(());
    }

    let scope = CleanupTransactionScope::begin(true)
        .map_err(|e| anyhow!("impossible d'ouvrir la transaction de nettoyage : {e}"))?;
    let result = futures_block_on(service.execute_smart_clean(&scans, None, ct));
    if result.success() {
        scope
            .commit()
            .map_err(|e| anyhow!("transaction non validée : {e}"))?;
    } else if let Err(error) = scope.rollback(backups.as_ref()) {
        eprintln!("Rollback incomplet : {error}");
    }

    println!("Nettoyage intelligent terminé.");
    println!("  Éléments nettoyés : {}", result.items_cleaned);
    println!("  Espace libéré     : {}", format_size(result.bytes_freed));
    if result.success() {
        println!("  Aucune erreur.");
        Ok(())
    } else {
        println!("  Erreurs :");
        for error in &result.errors {
            println!("    - {error}");
        }
        bail!("le nettoyage intelligent a signalé des erreurs")
    }
}

// -------------------------------------------------------------------------
// recovery — reprise des transactions interrompues
// -------------------------------------------------------------------------

pub fn cmd_recovery(apply: bool) -> Result<()> {
    let manager = opencleaner_core::transactions::manager()
        .ok_or_else(|| anyhow!("gestionnaire de transactions non initialisé"))?;
    let pending = manager.unfinished_details();
    if pending.is_empty() {
        println!("Aucune transaction inachevée.");
        return Ok(());
    }
    println!("{} transaction(s) inachevée(s) :", pending.len());
    for (id, created, operations) in &pending {
        println!(
            "  {id} · {} · {operations} opération(s)",
            created.format("%Y-%m-%d %H:%M UTC")
        );
    }
    if !apply {
        println!("Utilisez --apply pour restaurer les sauvegardes associées.");
        return Ok(());
    }
    let backups = shared_backups()?;
    let mut failures = 0;
    for (id, _, _) in pending {
        match manager.rollback(&id, backups.as_ref()) {
            Ok(report) if report.rolled_back => {
                println!("  {id} : restauré ({})", report.restored.join(", "));
            }
            Ok(report) => {
                println!(
                    "  {id} : conservé (transaction sans sauvegarde, {} élément(s))",
                    report.restored.len()
                );
            }
            Err(error) => {
                failures += 1;
                eprintln!("  {id} : reprise incomplète : {error}");
            }
        }
    }
    if failures == 0 {
        println!("Reprise terminée.");
        Ok(())
    } else {
        bail!("{failures} reprise(s) incomplète(s)")
    }
}

// -------------------------------------------------------------------------
// scheduled-run - mode sans interface du Planificateur Windows
// -------------------------------------------------------------------------

pub fn cmd_scheduled_run() -> Result<()> {
    use opencleaner_core::scheduler::SchedulerService;
    use opencleaner_core::security::FileGuardianTrait;

    let config = SchedulerService::load_config(None);
    let backups = shared_backups()?;
    let guardian: Arc<dyn FileGuardianTrait> = Arc::new(FileGuardian::new(backups.clone()));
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
    println!(
        "Nettoyage planifié : {} fichier(s), {} octet(s), {} erreur(s).",
        report.record.files_cleaned, report.record.bytes_processed, report.record.failures
    );
    if report.exit_code() == 0 {
        Ok(())
    } else {
        bail!("le nettoyage planifié a signalé des erreurs")
    }
}

// -------------------------------------------------------------------------
// tools — services partagés
// -------------------------------------------------------------------------

pub fn cmd_tools(action: ToolCommand) -> Result<()> {
    match action {
        ToolCommand::Treemap { root } => {
            use opencleaner_core::tools::{DiskUsageOptions, DiskUsageService};
            let result = DiskUsageService::scan(
                &root,
                Some(DiskUsageOptions::default()),
                None,
                CancellationToken::new(),
            )
            .map_err(|error| anyhow!("analyse disque impossible : {error}"))?;
            println!(
                "{} : {} · {} fichier(s) · {} dossier(s) · {} ignoré(s)",
                root.display(),
                format_size(result.total_size),
                result.total_files,
                result.total_directories,
                result.skipped_entries
            );
            for child in result.root.children.iter().take(20) {
                println!(
                    "  {:<44} {:>12}",
                    truncate(&child.name, 44),
                    format_size(child.size)
                );
            }
            if !result.largest_files.is_empty() {
                println!("Plus gros fichiers :");
                for file in result.largest_files.iter().take(10) {
                    println!(
                        "  {:<70} {:>12}",
                        truncate(&file.full_path, 70),
                        format_size(file.size)
                    );
                }
            }
        }
        ToolCommand::WingetList => {
            use opencleaner_core::tools::WingetUpgradeService;
            let list = WingetUpgradeService::list(CancellationToken::new(), None, "winget")
                .map_err(|error| anyhow!("winget indisponible : {error}"))?;
            if list.parse_failed {
                eprintln!("Avertissement : sortie winget partiellement analysée.");
            }
            for warning in &list.warnings {
                eprintln!("Avertissement : {warning}");
            }
            if list.items.is_empty() {
                println!("Aucune mise à jour winget disponible.");
            } else {
                println!(
                    "{:<48} {:<18} {:<18} {}",
                    "Application", "Actuelle", "Disponible", "Source"
                );
                for item in &list.items {
                    println!(
                        "{:<48} {:<18} {:<18} {}",
                        truncate(&item.name, 48),
                        if item.current_version.is_empty() {
                            "?"
                        } else {
                            &item.current_version
                        },
                        if item.available_version.is_empty() {
                            "?"
                        } else {
                            &item.available_version
                        },
                        item.source
                    );
                }
            }
        }
        ToolCommand::StartupList => {
            use opencleaner_core::tools::StartupItemService;
            let items = StartupItemService::get_items();
            if items.is_empty() {
                println!("Aucun élément de démarrage lisible.");
            } else {
                for item in items {
                    println!(
                        "[{}] {:<36} {:<24} {}",
                        if item.is_enabled { "actif" } else { "off" },
                        truncate(&item.name, 36),
                        item.location_label(),
                        item.command
                    );
                }
            }
        }
    }
    Ok(())
}

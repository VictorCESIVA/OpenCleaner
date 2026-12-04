# OpenCleaner

> De l'air pour votre PC. — Utilitaire Windows open-source de nettoyage sûr et réversible, propulsé par **Rust + Tauri 2 + React**.

[![CI](https://github.com/VictorCESIVA/OpenCleaner/actions/workflows/ci.yml/badge.svg)](https://github.com/VictorCESIVA/OpenCleaner/actions/workflows/ci.yml)
[![Release](https://github.com/VictorCESIVA/OpenCleaner/actions/workflows/release.yml/badge.svg)](https://github.com/VictorCESIVA/OpenCleaner/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-emerald.svg)](LICENSE)

![OpenCleaner 2.0 — Nettoyage intelligent](docs/preview/tauri-v2-main.png)

## Fonctionnalités principales

- **Nettoyage intelligent & détaillé** : analyse en lecture seule des fichiers temporaires, miniatures, caches navigateurs, jeux (Steam), bureautique, outils développeurs (`npm`, `pip`, `Gradle`, `Cargo`/`VS Code`, `JetBrains`, `Docker`, `node_modules`) et entrées registre sûres.
- **Sauvegardes chiffrées & restauration** : chaque suppression avec sauvegarde chiffre les fichiers en **AES-256-GCM** avec vérification **SHA-256**, clé protégée par **DPAPI Windows** et code de récupération portable. Journal transactionnel **WAL** permettant la reprise après interruption.
- **Santé du PC (score / 100)** : diagnostic matériel et stockage en temps réel, suivi des tendances, vidage sécurisé de la corbeille et du cache DNS.
- **Analyseur d'espace disque** : arborescence interactive par carte proportionnelle (treemap), plus gros fichiers et taille des applications installées avec leurs icônes Windows natives.
- **Boîte à outils système** :
  - **Mises à jour (`winget` + auto-mise à jour)** : détection automatique des mises à jour `winget` et d'OpenCleaner via GitHub Releases, avec vérification **SHA-256** et redémarrage sécurisé.
  - **Démarrage** : activation/désactivation réversible des programmes au démarrage Windows avec estimation d'impact.
  - **Désinstallateur** : inventaire complet des applications installées avec icônes natives et lancement du désinstalleur officiel.
  - **Doublons** : détection par taille + empreinte **SHA-256** partielle puis complète, avec conservation garantie d'au moins une copie.
  - **Confidentialité** & **Effacement sécurisé** multi-passes.
- **Nettoyage planifié & CLI** : planificateur Windows (`schtasks`) et interface en ligne de commande via `opencleaner-cli.exe`.

![Santé du PC](docs/preview/tauri-v2-health.png)
![Mises à jour & logos natifs](docs/preview/tauri-v2-updates.png)

## Modèle de sécurité

1. **Aucune traversée de liens symboliques** : refus des points de jonction/réanalyse, flux alternatifs (ADS), noms courts `8.3` et chemins relatifs.
2. **Zones système protégées** : blocage strict de `Windows`, `Program Files`, des profils d'autres utilisateurs et des fichiers critiques (`pagefile.sys`, `ntuser.dat`, etc.).
3. **Exclusions utilisateur prioritaires** : filtrées dès l'analyse et revérifiées avant toute suppression.
4. **Sauvegarde vérifiée ou refus** : si une sauvegarde échoue, la suppression n'a pas lieu.
5. **Contrôle TOCTOU** : chaque fichier est revérifié par hash immédiatement avant suppression via handle exclusif Windows.
6. **Compatibilité 1.7.1** : lit, vérifie et restaure les sauvegardes chiffrées et préférences créées par OpenCleaner 1.x.

## Installation (Windows 10/11 x64)

Téléchargez la dernière version depuis la page [GitHub Releases](https://github.com/VictorCESIVA/OpenCleaner/releases/latest) :

- **Version portable** : `OpenCleaner-2.0.0-win-x64-Portable.zip` — décompressez et lancez `opencleaner-ui.exe`.
- **Installateur utilisateur** : `OpenCleaner-2.0.0-win-x64-Installer.zip` — vérifie les empreintes SHA-256 puis installe sans droits administrateur dans `%LOCALAPPDATA%\Programs\OpenCleaner` :

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Launch
```

### Mises à jour automatiques

Au démarrage, OpenCleaner vérifie silencieusement la dernière release GitHub. Si l'option **Télécharger les mises à jour en arrière-plan** est activée dans *Paramètres*, l'archive portable est téléchargée et vérifiée par SHA-256 automatiquement ; l'installation et le redémarrage ne démarrent qu'après votre clic sur **Installer et redémarrer**.

## Architecture du workspace

| Composant | Rôle |
| --- | --- |
| [`crates/opencleaner-contracts`](crates/opencleaner-contracts) | Modèles partagés, niveaux de risque, formateur de tailles, traits plugins/sauvegardes, annulation |
| [`crates/opencleaner-core`](crates/opencleaner-core) | Gardien fichiers/registre, chiffrement AES-256-GCM + DPAPI, WAL, santé du PC, planificateur, outils |
| [`crates/opencleaner-plugins`](crates/opencleaner-plugins) | Plugins de nettoyage (système, navigateurs, dev, doublons, confidentialité, registre, disque) |
| [`crates/opencleaner-ui`](crates/opencleaner-ui) | Backend Tauri 2, extraction d'icônes Win32 natives, auto-updater GitHub |
| [`ui/`](ui) | Interface React 19 + TypeScript + Tailwind CSS (thème Graphite clair/sombre, FR/EN) |
| [`crates/opencleaner-cli`](crates/opencleaner-cli) | CLI headless (`analyze`, `clean`, `smart-clean`, `health`, `backup`, `exclusions`, `duplicates`) |

## Compiler depuis les sources

Prérequis : **Rust** (stable, MSVC x64 sous Windows) et **Node.js 22+** (`npm`).

```powershell
# 1. Construire le frontend React
Push-Location ui
npm install --no-audit --no-fund
npm run build
Pop-Location

# 2. Tester et compiler le workspace Rust
cargo test --workspace
cargo build --release --workspace

# 3. Empaqueter les archives Portable & Installer dans dist/
.\package.ps1 -Version 2.0.0 -SkipBuild
```

## Licence

MIT — voir [LICENSE](LICENSE).

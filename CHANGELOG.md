# Changelog

## [2.0.0]

OpenCleaner passe entièrement sous **Rust + Tauri 2 + React**. Le runtime .NET n'est plus nécessaire, l'interface adopte une palette **Graphite** repensée pour plus de densité et de lisibilité, et toutes les garanties de sécurité et sauvegardes des versions 1.x sont conservées.

### Nouvelle interface Tauri 2 & thème Graphite

- **Interface bureau Tauri 2 + React + TypeScript + Tailwind CSS** en remplacement de WPF, avec barre de titre personnalisée, fil d'Ariane cliquable et lecture en direct de la RAM et du disque système.
- **Barre latérale unifiée en un clic** : accès direct à *Nettoyage intelligent*, *Nettoyage détaillé*, *Santé du PC* (score live), *Espace disque* (espace libre et jauge intégrée), aux 6 outils (*Mises à jour*, *Démarrage*, *Désinstaller*, *Doublons*, *Confidentialité*, *Effacement sécurisé*) et à *Restauration*, avec panneau RAM et corbeille en pied de barre.
- **Thème Graphite clair et sombre** sans dégradés superflus ni imbrication excessive de cartes, avec 7 couleurs d'accentuation plus sélection personnalisée en hexadécimal, et interface bilingue **FR / EN**.
- **Santé du PC enrichie** : score sur 100 avec 5 sous-catégories, informations matérielles (OS, processeur, RAM, uptime), recommandations actionnables, entretien rapide (corbeille, cache DNS), tendance d'espace libre et détail de chaque volume.

### Réécriture complète en Rust

- Workspace structuré en 5 crates : `opencleaner-contracts`, `opencleaner-core`, `opencleaner-plugins`, `opencleaner-cli` et `opencleaner-ui`.
- **Aucune dépendance .NET** : binaires natifs Windows x64 autonomes (`opencleaner-ui.exe` et `opencleaner-cli.exe`).
- **Interface en ligne de commande complète** (`opencleaner-cli.exe`) pour l'analyse, le nettoyage intelligent ou ciblé, la santé du PC, la gestion des sauvegardes, des doublons et des exclusions.

### Mises à jour automatiques & logos Windows natifs

- **Extraction native des icônes Windows (Win32)** pour afficher les vrais logos des logiciels dans *Mises à jour*, *Démarrage*, *Désinstaller* et *Espace disque → Applications*.
- **Mise à jour automatique d'OpenCleaner via GitHub Releases** : vérification silencieuse au démarrage, bannière discrète en haut de la fenêtre, badge dans la barre latérale, notes de version lisibles et téléchargement optionnel en arrière-plan activable dans **Paramètres**.
- **Installation maîtrisée et vérifiée** : l'archive portable est systématiquement vérifiée par **SHA-256** face au manifeste `RELEASE.json`, et le remplacement avec redémarrage n'a lieu qu'après votre clic explicite sur **Installer et redémarrer**.
- **Mises à jour d'applications `winget`** avec sélection groupée, détails techniques repliables et annulation à la demande.

### Sécurité & compatibilité 1.7.1

- **Journalisation WAL (`transactions.rust.json`)** avec verrou exclusif, reprise après interruption et restauration inverse en cas d'annulation ou d'échec.
- **Contrôles stricts avant suppression** : refus des liens symboliques/jonctions/ADS/chemins courts 8.3, blocage des répertoires système critiques, priorité aux exclusions utilisateur et re-vérification par empreinte + handle exclusif Windows (TOCTOU).
- **Compatibilité ascendante 1.7.1** : lecture, vérification et restauration en place des sauvegardes chiffrées AES-256-GCM (`OCBK0001`), clés DPAPI, codes de récupération, transactions SQLite et préférences créés par OpenCleaner 1.x.

### Validation

- **197 tests réussis, 0 échec** (`cargo test --workspace` validé localement et sur GitHub Actions `windows-latest`), build frontend (`tsc && vite build`), `cargo fmt --check`, `cargo clippy` et compilation Release complète.

### Installation

- **Installateur utilisateur (sans droits administrateur)** : téléchargez `OpenCleaner-2.0.0-win-x64-Installer.zip`, extrayez l'archive puis exécutez `install.ps1` (`.\install.ps1 -Launch`).
- **Version portable** : téléchargez `OpenCleaner-2.0.0-win-x64-Portable.zip`, extrayez et lancez `opencleaner-ui.exe`.

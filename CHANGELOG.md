# Changelog

## [2.0.0]

### Nouveautés majeures
- **Réécriture complète en Rust** (`opencleaner-contracts`, `opencleaner-core`, `opencleaner-plugins`, `opencleaner-cli`, `opencleaner-ui`) supprimant la dépendance au runtime .NET.
- **Interface Tauri 2 + React + TypeScript + Tailwind CSS** sur thème **Graphite** (modes sombre et clair, 7 couleurs d'accent + couleur personnalisée hexadécimale, bilingue FR/EN).
- **Barre latérale unifiée en 1 clic** regroupant *Nettoyage intelligent*, *Nettoyage détaillé*, *Santé du PC* (score live), *Espace disque* (barre d'occupation et espace libre), les 6 outils (*Mises à jour*, *Démarrage*, *Désinstaller*, *Doublons*, *Confidentialité*, *Effacement sécurisé*) et *Restauration*, avec télémétrie RAM et corbeille en pied de menu.
- **Extraction native des icônes Windows (Win32)** pour *Mises à jour*, *Démarrage*, *Désinstaller* et *Espace disque → Applications*.
- **Mise à jour automatique via GitHub Releases** : vérification silencieuse au démarrage, bannière de notification en haut de l'interface, téléchargement optionnel en arrière-plan dans *Paramètres*, vérification SHA-256 face au manifeste `RELEASE.json` et remplacement avec redémarrage sécurisé.
- **Fiabilité renforcée** : journalisation WAL dans `transactions.rust.json`, verrou exclusif, vérification TOCTOU par handle Windows, chiffrement AES-256-GCM des sauvegardes et compatibilité ascendante avec les sauvegardes, transactions et préférences 1.7.1.

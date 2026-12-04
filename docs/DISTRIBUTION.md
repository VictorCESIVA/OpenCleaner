# Distribution Windows x64

## Artefacts locaux

`package.ps1` construit le frontend React (`ui/dist`) et les binaires Release Rust, puis produit dans `dist/` :

- `OpenCleaner-<version>-win-x64-Portable.zip` : `opencleaner-ui.exe`, `opencleaner-cli.exe`, `version.txt`, licence et README ;
- `OpenCleaner-<version>-win-x64-Installer.zip` : les mêmes binaires, `install.ps1`, `version.txt` et `payload-manifest.json` avec les empreintes SHA-256 ;
- `OpenCleaner-<version>-SHA256SUMS.txt` ;
- `OpenCleaner-<version>-RELEASE.json` : version, architecture, horodatage, statut de signature et empreintes.

Commande :

```powershell
.\package.ps1 -Version 2.0.0
```

## Installateur

`packaging/install.ps1` est un installateur utilisateur autonome :

1. refuse une architecture non x64 ou une instance OpenCleaner ouverte ;
2. vérifie chaque SHA-256 du manifeste `payload-manifest.json` avant toute copie ;
3. installe dans `%LOCALAPPDATA%\Programs\OpenCleaner` (sans élévation requise) ;
4. crée un raccourci dans le menu Démarrer et une entrée « Applications et fonctionnalités » HKCU avec la version du manifeste ;
5. ne touche ni `%LOCALAPPDATA%\OpenCleaner` (sauvegardes, journal, historique) ni `%APPDATA%\OpenCleaner` (préférences, exclusions, planification).

Désinstallation :

```powershell
powershell -File install.ps1 -Uninstall
```

Ajouter `-RemoveData` supprime explicitement les données applicatives après la désinstallation.

## Mise à jour automatique de l'application

1. Au démarrage (après 1,5 s) ou sur clic dans **Outils → Mises à jour**, OpenCleaner interroge `https://api.github.com/repos/VictorCESIVA/OpenCleaner/releases/latest` (sans ouvrir de fenêtre console).
2. Si une version supérieure est publiée, une bannière discrète apparaît en haut de l'application et l'onglet **Mises à jour** affiche le badge de version et les notes de release.
3. Si l'option **Télécharger les mises à jour en arrière-plan** est activée dans **Paramètres**, l'archive portable et `OpenCleaner-<version>-RELEASE.json` sont téléchargés dans `%LOCALAPPDATA%\OpenCleaner\Updates\<version>`.
4. Le SHA-256 du zip est systématiquement vérifié face au manifeste avant toute extraction dans `staged/`.
5. L'installation attend toujours le clic explicite sur **Installer et redémarrer** : un script PowerShell détaché (`apply-update.ps1`) attend la fermeture d'OpenCleaner, remplace `opencleaner-ui.exe` / `opencleaner-cli.exe` / `version.txt` avec nouvelles tentatives en cas de verrouillage temporaire, met à jour l'entrée de désinstallation HKCU si présente, puis relance l'application.

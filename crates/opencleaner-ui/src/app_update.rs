//! OpenCleaner self-update: check GitHub releases, download the portable zip
//! and release manifest, verify SHA-256, then hand off to a detached updater
//! script only after the user explicitly clicks install.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use serde::Deserialize;
use sha2::Digest;

const REPO: &str = "VictorCESIVA/OpenCleaner";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AppUpdate {
    pub version: String,
    pub notes: String,
    pub zip_name: String,
    pub zip_url: String,
    pub manifest_url: Option<String>,
    #[serde(default)]
    pub staged_dir: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct ReleaseManifest {
    #[serde(default)]
    artifacts: Vec<ManifestArtifact>,
}

#[derive(Debug, Deserialize)]
struct ManifestArtifact {
    name: String,
    sha256: String,
}

pub fn update_dir(version: &str) -> PathBuf {
    opencleaner_core::paths::open_cleaner_local()
        .join("Updates")
        .join(version)
}

/// Checks if a previously verified update for `version` is already staged on disk.
pub fn find_staged_dir(version: &str) -> Option<PathBuf> {
    find_staged_dir_in(&update_dir(version))
}

fn find_staged_dir_in(version_dir: &Path) -> Option<PathBuf> {
    let staging = version_dir.join("staged");
    staging
        .join("opencleaner-ui.exe")
        .is_file()
        .then_some(staging)
}

fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("curl");
    no_window(&mut cmd).args(args);
    let output = cmd
        .output()
        .map_err(|error| format!("curl indisponible : {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "curl a échoué ({}) : {}",
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

/// Returns `Some` only when the latest published release is newer than the
/// running build. Network or parse failures are reported, never hidden.
pub fn check_latest() -> Result<Option<AppUpdate>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = curl(&[
        "-fsSL",
        "-H",
        "User-Agent: OpenCleaner-Updater",
        "-H",
        "Accept: application/vnd.github+json",
        &url,
    ])?;
    let release: GitHubRelease =
        serde_json::from_slice(&body).map_err(|e| format!("réponse GitHub invalide : {e}"))?;
    let version = release.tag_name.trim_start_matches(['v', 'V']).to_owned();
    if !is_newer(&version, CURRENT_VERSION) {
        return Ok(None);
    }
    let zip = release
        .assets
        .iter()
        .find(|asset| asset.name.ends_with("-Portable.zip"))
        .ok_or_else(|| "aucune archive portable dans la dernière version.".to_owned())?;
    let manifest = release
        .assets
        .iter()
        .find(|asset| asset.name.ends_with("-RELEASE.json"));
    let staged_dir = find_staged_dir(&version).map(|p| p.to_string_lossy().into_owned());
    Ok(Some(AppUpdate {
        version,
        notes: release.body,
        zip_name: zip.name.clone(),
        zip_url: zip.browser_download_url.clone(),
        manifest_url: manifest.map(|a| a.browser_download_url.clone()),
        staged_dir,
    }))
}

/// Downloads the archive and manifest into the local update directory and
/// verifies the archive SHA-256 against the manifest.
pub fn download(update: &AppUpdate) -> Result<PathBuf, String> {
    let dir = update_dir(&update.version);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip_path = dir.join(&update.zip_name);
    if zip_path.is_file() {
        let _ = fs::remove_file(&zip_path);
    }
    let zip_str = zip_path.to_string_lossy().into_owned();
    curl(&["-fsSL", "-L", "-o", &zip_str, &update.zip_url])?;

    let manifest_url = update
        .manifest_url
        .as_deref()
        .ok_or_else(|| "manifeste SHA-256 absent de la version publiée.".to_owned())?;
    let manifest_bytes = curl(&[
        "-fsSL",
        "-L",
        "-H",
        "User-Agent: OpenCleaner-Updater",
        manifest_url,
    ])?;
    let manifest: ReleaseManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("manifeste de version invalide : {e}"))?;
    let expected = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.name.eq_ignore_ascii_case(&update.zip_name))
        .ok_or_else(|| "empreinte de l'archive absente du manifeste.".to_owned())?;
    let actual = sha256_file(&zip_path)?;
    if !actual.eq_ignore_ascii_case(&expected.sha256) {
        let _ = fs::remove_file(&zip_path);
        return Err(format!(
            "contrôle d'intégrité échoué : attendu {}, obtenu {actual}",
            expected.sha256
        ));
    }
    Ok(zip_path)
}

/// Extracts the portable archive with the Windows `tar` utility and returns
/// the directory containing `opencleaner-ui.exe`.
pub fn stage(zip_path: &Path) -> Result<PathBuf, String> {
    let parent = zip_path
        .parent()
        .ok_or_else(|| "répertoire de mise à jour invalide.".to_owned())?;
    let staging = parent.join("staged");
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("tar");
    no_window(&mut cmd).args([
        "-xf",
        &zip_path.to_string_lossy(),
        "-C",
        &staging.to_string_lossy(),
    ]);
    let status = cmd
        .status()
        .map_err(|e| format!("extraction impossible : {e}"))?;
    if !status.success() {
        return Err("l'archive de mise à jour n'a pas pu être extraite.".to_owned());
    }
    let ui = staging.join("opencleaner-ui.exe");
    if !ui.is_file() {
        return Err("l'archive ne contient pas opencleaner-ui.exe.".to_owned());
    }
    Ok(staging)
}

/// Spawns a detached updater that waits for this process to exit, copies the
/// verified binaries and restarts the UI. The caller must only invoke this
/// after an explicit user click.
pub fn launch_install(staging: &Path) -> Result<(), String> {
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = current
        .parent()
        .ok_or_else(|| "répertoire d'installation introuvable.".to_owned())?
        .to_path_buf();
    let staged_ui = staging.join("opencleaner-ui.exe");
    if !staged_ui.is_file() {
        return Err("l'archive de mise à jour ne contient pas opencleaner-ui.exe.".to_owned());
    }

    let pid = std::process::id();
    let script_dir = staging.parent().unwrap_or(&target);
    let script = script_dir.join("apply-update.ps1");

    let ps_quote = |p: &Path| p.display().to_string().replace('\'', "''");

    let staged_cli = staging.join("opencleaner-cli.exe");
    let cli_copy = if staged_cli.is_file() {
        format!(
            "Copy-Item '{}' '{}' -Force\n",
            ps_quote(&staged_cli),
            ps_quote(&target.join("opencleaner-cli.exe"))
        )
    } else {
        String::new()
    };

    let staged_version = staging.join("version.txt");
    let version_steps = if staged_version.is_file() {
        format!(
            "Copy-Item '{}' '{}' -Force\n\
             $newVer = (Get-Content '{}' -Raw).Trim()\n\
             $uninstKey = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\OpenCleaner'\n\
             if ($newVer -and (Test-Path $uninstKey)) {{\n\
               Set-ItemProperty $uninstKey -Name DisplayVersion -Value $newVer -ErrorAction SilentlyContinue\n\
               Set-ItemProperty $uninstKey -Name DisplayName -Value \"OpenCleaner $newVer\" -ErrorAction SilentlyContinue\n\
             }}\n",
            ps_quote(&staged_version),
            ps_quote(&target.join("version.txt")),
            ps_quote(&staged_version),
        )
    } else {
        String::new()
    };

    let content = format!(
        "$ErrorActionPreference='Stop'\n\
         Wait-Process -Id {pid} -ErrorAction SilentlyContinue\n\
         Start-Sleep -Milliseconds 350\n\
         $copied = $false\n\
         for ($i = 0; $i -lt 10; $i++) {{\n\
           try {{\n\
             Copy-Item '{}' '{}' -Force\n\
             $copied = $true\n\
             break\n\
           }} catch {{\n\
             Start-Sleep -Milliseconds 250\n\
           }}\n\
         }}\n\
         if (-not $copied) {{ throw 'Impossible de remplacer opencleaner-ui.exe' }}\n\
         {cli_copy}\
         {version_steps}\
         Start-Process '{}'\n\
         Remove-Item $PSCommandPath -Force -ErrorAction SilentlyContinue\n",
        ps_quote(&staged_ui),
        ps_quote(&current),
        ps_quote(&current),
    );

    fs::write(&script, content).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("powershell");
    no_window(&mut cmd).args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
        &script.to_string_lossy(),
    ]);
    cmd.spawn()
        .map_err(|e| format!("lancement de la mise à jour impossible : {e}"))?;
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(hex::encode_upper(sha2::Sha256::digest(&bytes)))
}

/// Dotted numeric comparison with a pre-release suffix treated as older.
fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |value: &str| -> Vec<u32> {
        value
            .split(['-', '+'])
            .next()
            .unwrap_or(value)
            .split('.')
            .map(|part| part.parse::<u32>().unwrap_or(0))
            .collect()
    };
    let a = parse(candidate);
    let b = parse(current);
    for index in 0..a.len().max(b.len()) {
        let left = a.get(index).copied().unwrap_or(0);
        let right = b.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_tags_and_prereleases() {
        assert!(is_newer("2.0.1", "2.0.0"));
        assert!(is_newer("2.1.0", "2.0.9"));
        assert!(!is_newer("2.0.0", "2.0.0"));
        assert!(!is_newer("1.7.1", "2.0.0"));
        assert!(is_newer("2.1.0-beta.1", "2.0.0"));
        assert!(!is_newer("2.0.0-beta.1", "2.0.0"));
    }

    #[test]
    fn release_manifest_finds_artifact_hash() {
        let manifest: ReleaseManifest = serde_json::from_str(
            r#"{"artifacts":[{"name":"OpenCleaner-2.0.0-win-x64-Portable.zip","sha256":"ABC"}]}"#,
        )
        .unwrap();
        let artifact = manifest
            .artifacts
            .iter()
            .find(|a| a.name.ends_with("-Portable.zip"))
            .unwrap();
        assert_eq!(artifact.sha256, "ABC");
    }

    #[test]
    fn find_staged_dir_detects_extracted_binary() {
        let root = std::env::temp_dir().join(format!(
            "oc-staged-test-{}",
            uuid::Uuid::new_v4().as_simple()
        ));
        let staged = root.join("staged");
        fs::create_dir_all(&staged).unwrap();
        assert!(find_staged_dir_in(&root).is_none());
        fs::write(staged.join("opencleaner-ui.exe"), b"mz").unwrap();
        assert_eq!(find_staged_dir_in(&root).as_deref(), Some(staged.as_path()));
        let _ = fs::remove_dir_all(&root);
    }
}

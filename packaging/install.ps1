param(
    [switch]$Uninstall,
    [switch]$RemoveData,
    [switch]$Launch,
    [string]$InstallDir = '',
    [switch]$NoShortcuts,
    [switch]$NoRegistry
)

$ErrorActionPreference = 'Stop'
$appName = 'OpenCleaner'
$version = '2.0.0'
if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    $installDir = Join-Path $env:LOCALAPPDATA "Programs\$appName"
} else {
    $installDir = [IO.Path]::GetFullPath($InstallDir)
}
$startMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\$appName.lnk"
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) "$appName.lnk"
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenCleaner"

function Remove-Shortcuts {
    Remove-Item $startMenu -Force -ErrorAction SilentlyContinue
    Remove-Item $desktop -Force -ErrorAction SilentlyContinue
}

if ($Uninstall) {
    if (Get-Process -Name 'opencleaner-ui' -ErrorAction SilentlyContinue) {
        throw "Fermez OpenCleaner avant la désinstallation."
    }
    Remove-Shortcuts
    if (-not $NoRegistry) {
        Remove-Item $uninstallKey -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path $installDir) {
        Remove-Item $installDir -Recurse -Force
    }
    if ($RemoveData) {
        Remove-Item (Join-Path $env:LOCALAPPDATA 'OpenCleaner') -Recurse -Force -ErrorAction SilentlyContinue
        Remove-Item (Join-Path $env:APPDATA 'OpenCleaner') -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host "OpenCleaner désinstallé. Les sauvegardes et préférences sont conservées."
    exit 0
}

if (-not [Environment]::Is64BitOperatingSystem) {
    throw "OpenCleaner nécessite Windows x64."
}
if (Get-Process -Name 'opencleaner-ui' -ErrorAction SilentlyContinue) {
    throw "Fermez OpenCleaner avant l'installation."
}
if (-not (Test-Path (Join-Path $PSScriptRoot 'payload-manifest.json'))) {
    throw "Manifeste d'installation absent : exécutez install.ps1 depuis l'archive extraite."
}

$manifest = Get-Content (Join-Path $PSScriptRoot 'payload-manifest.json') -Raw | ConvertFrom-Json
if ($manifest.version) {
    $version = [string]$manifest.version
}
foreach ($entry in $manifest.files) {
    $path = Join-Path $PSScriptRoot $entry.name
    if (-not (Test-Path $path)) { throw "Fichier manquant : $($entry.name)" }
    $hash = (Get-FileHash $path -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $entry.sha256) {
        throw "Contrôle d'intégrité échoué pour $($entry.name)."
    }
}

New-Item -ItemType Directory -Force -Path $installDir | Out-Null
$staging = Join-Path $installDir '.staging'
if (Test-Path $staging) { Remove-Item $staging -Recurse -Force }
New-Item -ItemType Directory -Force -Path $staging | Out-Null
try {
    foreach ($entry in $manifest.files) {
        Copy-Item (Join-Path $PSScriptRoot $entry.name) (Join-Path $staging $entry.name)
    }
    Copy-Item $PSCommandPath (Join-Path $staging 'install.ps1')
    foreach ($file in Get-ChildItem $staging) {
        $destination = Join-Path $installDir $file.Name
        if (Test-Path $destination) { Remove-Item $destination -Force }
        Move-Item $file.FullName $destination
    }
}
finally {
    Remove-Item $staging -Recurse -Force -ErrorAction SilentlyContinue
}

$shell = New-Object -ComObject WScript.Shell
if (-not $NoShortcuts) {
    $shortcut = $shell.CreateShortcut($startMenu)
    $shortcut.TargetPath = Join-Path $installDir 'opencleaner-ui.exe'
    $shortcut.WorkingDirectory = $installDir
    $shortcut.Description = 'OpenCleaner - nettoyage sûr et réversible'
    $shortcut.Save()
}

if (-not $NoRegistry) {
    New-Item -Path $uninstallKey -Force | Out-Null
    Set-ItemProperty $uninstallKey -Name DisplayName -Value "OpenCleaner $version"
    Set-ItemProperty $uninstallKey -Name DisplayVersion -Value $version
    Set-ItemProperty $uninstallKey -Name Publisher -Value 'OpenCleaner'
    Set-ItemProperty $uninstallKey -Name InstallLocation -Value $installDir
    Set-ItemProperty $uninstallKey -Name DisplayIcon -Value (Join-Path $installDir 'opencleaner-ui.exe')
    Set-ItemProperty $uninstallKey -Name UninstallString -Value ('powershell.exe -NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $installDir 'install.ps1') + '" -Uninstall')
    Set-ItemProperty $uninstallKey -Name NoModify -Value 1 -Type DWord
    Set-ItemProperty $uninstallKey -Name NoRepair -Value 1 -Type DWord
}

Write-Host "OpenCleaner $version installé dans $installDir"
Write-Host "Les sauvegardes et préférences existantes n'ont pas été modifiées."
if ($Launch) {
    Start-Process (Join-Path $installDir 'opencleaner-ui.exe')
}

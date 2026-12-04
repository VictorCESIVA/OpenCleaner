param(
    [string]$Version = "2.0.0",
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$root = $PSScriptRoot
$dist = Join-Path $root 'dist'
$work = Join-Path $dist 'work'
$portable = Join-Path $dist "OpenCleaner-$Version-win-x64-Portable"
$installer = Join-Path $dist "OpenCleaner-$Version-win-x64-Installer"

Push-Location $root
try {
    if (-not $SkipBuild) {
        Push-Location (Join-Path $root 'ui')
        try {
            npm run build
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        }
        finally {
            Pop-Location
        }
        cargo build --release --workspace --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    foreach ($path in @($work, $portable, $installer)) {
        if (Test-Path $path) { Remove-Item -Recurse -Force $path }
        New-Item -ItemType Directory -Force -Path $path | Out-Null
    }
    if (-not (Test-Path $dist)) {
        New-Item -ItemType Directory -Force -Path $dist | Out-Null
    }
    Remove-Item (Join-Path $dist "OpenCleaner-$Version-win-x64-Portable.zip"), `
        (Join-Path $dist "OpenCleaner-$Version-win-x64-Installer.zip"), `
        (Join-Path $dist "OpenCleaner-$Version-SHA256SUMS.txt"), `
        (Join-Path $dist "OpenCleaner-$Version-RELEASE.json") -ErrorAction SilentlyContinue

    $binaries = @('opencleaner-ui.exe', 'opencleaner-cli.exe')
    foreach ($binary in $binaries) {
        $source = Join-Path $root "target/release/$binary"
        if (-not (Test-Path $source)) { throw "Binaire Release absent : $source" }
        Copy-Item $source $portable
        Copy-Item $source $installer
    }
    Copy-Item (Join-Path $root 'LICENSE') $portable
    Copy-Item (Join-Path $root 'README.md') $portable
    Copy-Item (Join-Path $root 'LICENSE') $installer
    Copy-Item (Join-Path $root 'README.md') $installer
    Copy-Item (Join-Path $root 'packaging/install.ps1') $installer
    Set-Content (Join-Path $portable 'version.txt') $Version -Encoding ascii
    Set-Content (Join-Path $installer 'version.txt') $Version -Encoding ascii

    $payloadFiles = foreach ($file in Get-ChildItem $installer -File) {
        [ordered]@{
            name = $file.Name
            sha256 = (Get-FileHash $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        }
    }
    [ordered]@{
        version = $Version
        architecture = 'x64'
        files = $payloadFiles
    } | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $installer 'payload-manifest.json') -Encoding utf8

    $portableZip = Join-Path $dist "OpenCleaner-$Version-win-x64-Portable.zip"
    $installerZip = Join-Path $dist "OpenCleaner-$Version-win-x64-Installer.zip"
    Remove-Item $portableZip, $installerZip -ErrorAction SilentlyContinue
    Compress-Archive -Path (Join-Path $portable '*') -DestinationPath $portableZip
    Compress-Archive -Path (Join-Path $installer '*') -DestinationPath $installerZip

    $artifacts = @($portableZip, $installerZip) + (Get-ChildItem $portable -File | ForEach-Object { $_.FullName })
    $hashes = foreach ($file in $artifacts) {
        $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $([IO.Path]::GetFileName($file))"
    }
    $checksumPath = Join-Path $dist "OpenCleaner-$Version-SHA256SUMS.txt"
    $hashes | Set-Content $checksumPath -Encoding ascii

    $manifest = [ordered]@{
        version = $Version
        architecture = 'x64'
        built_at_utc = (Get-Date).ToUniversalTime().ToString('o')
        signing = 'unsigned (no code-signing certificate available in this environment)'
        files = foreach ($binary in $binaries) {
            [ordered]@{
                name = $binary
                sha256 = (Get-FileHash (Join-Path $portable $binary) -Algorithm SHA256).Hash.ToLowerInvariant()
            }
        }
        artifacts = foreach ($artifact in @($portableZip, $installerZip, $checksumPath)) {
            [ordered]@{
                name = [IO.Path]::GetFileName($artifact)
                sha256 = (Get-FileHash $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
            }
        }
    }
    $manifest | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $dist "OpenCleaner-$Version-RELEASE.json") -Encoding utf8
    Write-Host "Artefacts créés dans $dist"
    Get-ChildItem $dist -File | Select-Object Name, Length
}
finally {
    Pop-Location
}

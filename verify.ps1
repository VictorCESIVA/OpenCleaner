$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Push-Location $PSScriptRoot
try {
    Write-Host '=== UI build ==='
    npm --prefix ui run build
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '=== cargo test --workspace ==='
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '=== cargo build --release --workspace ==='
    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host '=== CLI help ==='
    cargo run --quiet -p opencleaner-cli -- --help
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
finally {
    Pop-Location
}

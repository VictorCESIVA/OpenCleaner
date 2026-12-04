$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Push-Location $PSScriptRoot
try {
    npm --prefix ui run build
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo build --workspace --all-targets
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo test --workspace
    exit $LASTEXITCODE
}
finally {
    Pop-Location
}

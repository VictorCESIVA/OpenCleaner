$exe = Join-Path $PSScriptRoot 'target\release\opencleaner-ui.exe'
$err = Join-Path $env:TEMP 'oc-ui-err.txt'
$out = Join-Path $env:TEMP 'oc-ui-out.txt'
$p = Start-Process -FilePath $exe -PassThru -RedirectStandardError $err -RedirectStandardOutput $out
Start-Sleep -Seconds 4
if (-not $p.HasExited) {
    Write-Output "UI process running (PID $($p.Id)) - no startup crash"
    Stop-Process -Id $p.Id -Force
} else {
    Write-Output "UI exited early with code $($p.ExitCode)"
}
Write-Output '--- stderr ---'
if (Test-Path $err) { Get-Content $err | Select-Object -First 10 }
Write-Output '--- stdout ---'
if (Test-Path $out) { Get-Content $out | Select-Object -First 10 }

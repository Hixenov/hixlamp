# Builds HixLamp, puts it into %USERPROFILE%\.hixlamp and starts it.
# Claude Code's settings are not touched: that is a menu item in the tray.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$env:CARGO_TARGET_DIR = "$env:USERPROFILE\.cache\hixlamp-target"
cargo build --release --manifest-path "$root\Cargo.toml"
if ($LASTEXITCODE) { throw 'The build failed.' }

$folder = "$env:USERPROFILE\.hixlamp"
$program = "$folder\hixlamp.exe"
New-Item -ItemType Directory -Force $folder | Out-Null
if (Test-Path $program) { Start-Process $program '--quit' -Wait }
# The old copy may need a moment to close, or may be busy with a hook.
foreach ($try in 1..20) {
    try { Copy-Item "$env:CARGO_TARGET_DIR\release\hixlamp.exe" $program -Force; break }
    catch { if ($try -eq 20) { throw }; Start-Sleep -Milliseconds 250 }
}
Start-Process $program
"HixLamp is running from $program"

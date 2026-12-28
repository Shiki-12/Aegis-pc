# Generates Tauri v2 Ed25519 updater signing keys OUTSIDE this repository.
# NEVER commit the private key (`aegis-pc.key`) or password to Git!

$keyDir = Join-Path $HOME ".tauri"
$keyPath = Join-Path $keyDir "aegis-pc.key"

if (-not (Test-Path $keyDir)) {
  New-Item -ItemType Directory -Path $keyDir | Out-Null
}

Write-Host "Generating Tauri updater keypair at: $keyPath" -ForegroundColor Cyan
npx tauri signer generate -w $keyPath

$pubPath = "$keyPath.pub"
if (Test-Path $pubPath) {
  Write-Host "`nPublic key saved to: $pubPath" -ForegroundColor Green
  Write-Host "Copy the line below into src-tauri/tauri.conf.json -> plugins.updater.pubkey:`n" -ForegroundColor Yellow
  Get-Content $pubPath
  Write-Host "`nBefore running 'npm run tauri build -- --bundles nsis', set:" -ForegroundColor Cyan
  Write-Host "  `$env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content -Raw `"$keyPath`")"
  Write-Host "  `$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = `"<your-password>`" (if set)"
}

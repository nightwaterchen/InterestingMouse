param([Parameter(ValueFromRemainingArguments = $true)][string[]]$CargoArguments)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent $PSScriptRoot
$config = Join-Path $rust 'artifacts\build-target.txt'
if (-not $env:CARGO_TARGET_DIR -and (Test-Path -LiteralPath $config)) {
    $env:CARGO_TARGET_DIR = [IO.Path]::GetFullPath((Get-Content -LiteralPath $config -Raw).Trim())
}
Push-Location -LiteralPath $rust
try {
    & cargo @CargoArguments
    exit $LASTEXITCODE
} finally {
    Pop-Location
}

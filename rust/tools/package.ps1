# Windows x64 portable build. Never install the app or change system settings here.
param([string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent $PSScriptRoot
$repo = Split-Path -Parent $rust
$version = (Select-String -LiteralPath "$rust\Cargo.toml" -Pattern '^version = "(.+)"$').Matches[0].Groups[1].Value
$name = "InterestingMouse-$version-win-x64"
if (-not $OutputDirectory) {
    $OutputDirectory = Join-Path $rust ('artifacts\' + $name + '-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
}
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
if (Test-Path -LiteralPath $OutputDirectory) { throw "Output already exists: $OutputDirectory" }
$config = Join-Path $rust 'artifacts\build-target.txt'
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } elseif (Test-Path -LiteralPath $config) {
    (Get-Content -LiteralPath $config -Raw).Trim()
} else { Join-Path $rust 'target' }
if (-not [IO.Path]::IsPathRooted($target)) { $target = Join-Path $rust $target }
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    # Cargo env flags override .cargo/config.toml, so keep the static CRT.
    $flags = @('-C', 'target-feature=+crt-static', '-C', 'link-arg=/PDBALTPATH:%_PDB%')
    $roots = @($repo, $target, $env:CARGO_HOME, $env:RUSTUP_HOME, $env:USERPROFILE, $env:TEMP)
    foreach ($path in $roots) {
        if ($path) { $flags += "--remap-path-prefix=$path=/build" }
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    & "$PSScriptRoot\cargo.ps1" -CargoArguments @('build','--locked','--release','--bin','InterestingMouse-Rust')
    if ($LASTEXITCODE) { throw 'Release build failed' }
    & "$PSScriptRoot\cargo.ps1" -CargoArguments @('build','--locked','--release','--no-default-features','--bin','InterestingMouse-Lite')
    if ($LASTEXITCODE) { throw 'Lite release build failed' }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
}
$folder = Join-Path $OutputDirectory $name
New-Item -ItemType Directory -Path $folder | Out-Null
Copy-Item -LiteralPath "$target\release\InterestingMouse-Rust.exe","$target\release\InterestingMouse-Lite.exe","$rust\THIRD-PARTY-NOTICES.md","$repo\LICENSE","$repo\README.md","$repo\PRIVACY.md" -Destination $folder
Copy-Item -LiteralPath "$rust\assets","$rust\licenses" -Destination $folder -Recurse
$zip = Join-Path $OutputDirectory "$name.zip"
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($folder, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
"$hash  $name.zip" | Set-Content -LiteralPath "$zip.sha256" -Encoding ascii
Write-Output $zip

# Builds the release deckd.exe: static C runtime (no VC++ redistributable needed) and no local paths
# (user name, checkout folder) inside the exe. Output: target-release\release\deckd.exe
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
# RUSTFLAGS replaces the flags from .cargo\config.toml, so crt-static is repeated here.
$env:RUSTFLAGS = "-C target-feature=+crt-static " +
    "--remap-path-prefix=$env:USERPROFILE\.cargo=cargo " +
    "--remap-path-prefix=$env:USERPROFILE\.rustup=rustup " +
    "--remap-path-prefix=$repo=deckd"
$env:CARGO_TARGET_DIR = Join-Path $repo 'target-release'
cargo build --release --manifest-path (Join-Path $repo 'Cargo.toml')
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$exe = Join-Path $env:CARGO_TARGET_DIR 'release\deckd.exe'
$text = [IO.File]::ReadAllText($exe, [Text.Encoding]::GetEncoding(28591))
$user = Split-Path $env:USERPROFILE -Leaf
# Paths are stored as written (case-sensitive check, so a word that holds the user name in another case does not count); DLL names vary in case.
foreach ($leak in @($user, $repo)) {
    if ($text.Contains($leak)) { throw "release exe still contains '$leak'" }
}
if ($text.IndexOf('vcruntime140.dll', [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw 'release exe needs vcruntime140.dll' }
"$exe"
(Get-FileHash $exe -Algorithm SHA256).Hash.ToLower()

<#
  Build the release installer on a Windows machine:

    scripts\package.ps1 -Arch arm64|x64 [-Sign] [-Channel stable|beta] [-BaseUrl https://downloads.example.org]

  1. cargo build --release for the whole workspace
  2. lumen-pack appends the program files to lumen-setup.exe -> dist\Lumen-<version>-<arch>.exe
  3. -Sign: every exe, and the installer, signed with the certificate named by
     LUMEN_SIGN_CERT_THUMBPRINT (a real code-signing certificate; none is in this repo)
  4. dist\feed-<channel>.json: the update-feed entry with the installer's SHA-256 and size
#>
param(
  [ValidateSet('arm64', 'x64')] [string]$Arch = 'x64',
  [switch]$Sign,
  [ValidateSet('stable', 'beta')] [string]$Channel = 'stable',
  [string]$BaseUrl = 'https://example.invalid/lumen'
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$target = if ($Arch -eq 'arm64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
cargo build --release --workspace --target $target
$bin = "target\$target\release"
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$programs = 'lumen-shell','lumen-dock','lumen-menubar','lumen-panels','lumen-spotlight','lumen-missioncontrol','lumen-settings','lumen-restore','lumen-guard','lumen-desktop' | ForEach-Object { "$bin\$_.exe" }

function Sign-File($path) {
  if (-not $env:LUMEN_SIGN_CERT_THUMBPRINT) { throw 'Set LUMEN_SIGN_CERT_THUMBPRINT to a code-signing certificate.' }
  signtool sign /sha1 $env:LUMEN_SIGN_CERT_THUMBPRINT /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $path
}
if ($Sign) { ($programs + "$bin\lumen-setup.exe") | ForEach-Object { Sign-File $_ } }

New-Item -ItemType Directory -Force dist | Out-Null
$out = "dist\Lumen-$version-$Arch.exe"
cargo run --release -q -p lumen-pack -- setup --setup "$bin\lumen-setup.exe" --out $out @programs
if ($Sign) { Sign-File $out }
$url = "$BaseUrl/Lumen-$version-$Arch.exe"
cargo run --release -q -p lumen-pack -- feed --version $version --url $url --package $out --channel $Channel | Set-Content "dist\feed-$Channel.json"
"built $out and dist\feed-$Channel.json"

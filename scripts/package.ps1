<#
  Build the release installer on a Windows machine:

    scripts\package.ps1 -Arch arm64|x64 [-Sign] [-Channel stable|beta] [-BaseUrl https://downloads.example.org]

  1. cargo build --release for the whole workspace
  2. macoz-pack appends the program files to macoz-setup.exe -> dist\Macoz-<version>-<arch>.exe
  3. -Sign: every exe, and the installer, signed with the certificate named by
     MACOZ_SIGN_CERT_THUMBPRINT (a real code-signing certificate; none is in this repo)
  4. dist\feed-<channel>-<arch>.json: the update-feed entry with the installer's SHA-256 and size.
     One file per architecture, so the x64 and arm64 builds of one release never overwrite each other's feed.
#>
param(
  [ValidateSet('arm64', 'x64')] [string]$Arch = 'x64',
  [switch]$Sign,
  [ValidateSet('stable', 'beta')] [string]$Channel = 'stable',
  [string]$BaseUrl = 'https://example.invalid/macoz'
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$target = if ($Arch -eq 'arm64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
cargo build --release --workspace --target $target
$bin = "target\$target\release"
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$programs = 'macoz-shell','macoz-dock','macoz-menubar','macoz-panels','macoz-spotlight','macoz-missioncontrol','macoz-settings','macoz-restore','macoz-guard','macoz-desktop','macoz-finder' | ForEach-Object { "$bin\$_.exe" }

function Sign-File($path) {
  if (-not $env:MACOZ_SIGN_CERT_THUMBPRINT) { throw 'Set MACOZ_SIGN_CERT_THUMBPRINT to a code-signing certificate.' }
  signtool sign /sha1 $env:MACOZ_SIGN_CERT_THUMBPRINT /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $path
}
if ($Sign) { ($programs + "$bin\macoz-setup.exe") | ForEach-Object { Sign-File $_ } }

New-Item -ItemType Directory -Force dist | Out-Null
$out = "dist\Macoz-$version-$Arch.exe"
cargo run --release -q -p macoz-pack -- setup --setup "$bin\macoz-setup.exe" --out $out @programs
if ($Sign) { Sign-File $out }
$url = "$BaseUrl/Macoz-$version-$Arch.exe"
$feed = "dist\feed-$Channel-$Arch.json"
cargo run --release -q -p macoz-pack -- feed --version $version --url $url --package $out --channel $Channel | Set-Content $feed
"built $out and $feed"

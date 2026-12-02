<#
  Build, install or remove the Lumen test package (lumen-panels.exe with package identity).

    lumen-package.ps1 -Install -ExePath C:\...\target\debug\lumen-panels.exe -Arch arm64
    lumen-package.ps1 -Remove

  What -Install does, in this order, and all of it undone by -Remove:
    1. lays the package out in %LOCALAPPDATA%\Lumen\package-layout
    2. creates a self-signed code-signing certificate "CN=Lumen Test" (current user)
    3. adds that certificate to LocalMachine\TrustedPeople  <- a trust decision: only for test
       machines. Needs an elevated prompt. A released build is signed with a real certificate.
    4. packs and signs Lumen.Shell.msix, and installs it
  The package ID is Lumen.Shell_<hash>; the app is started with
    shell:AppsFolder\<PackageFamilyName>!LumenPanels
#>
param(
  [switch]$Install, [switch]$Remove,
  [string]$ExePath, [ValidateSet('arm64', 'x64')] [string]$Arch = 'arm64',
  [string]$Repo = (Split-Path -Parent $PSScriptRoot | Split-Path -Parent)
)
$ErrorActionPreference = 'Stop'
$subject = 'CN=Lumen Test'
$layout = Join-Path $env:LOCALAPPDATA 'Lumen\package-layout'
$msix = Join-Path $env:LOCALAPPDATA 'Lumen\Lumen.Shell.msix'

function Find-SdkTool($name) {
  Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Recurse -Filter $name -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match "\\$Arch\\" -or $_.FullName -match '\\x64\\' } |
    Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
}

if ($Remove) {
  Get-AppxPackage Lumen.Shell -ErrorAction SilentlyContinue | Remove-AppxPackage
  Get-ChildItem Cert:\LocalMachine\TrustedPeople | Where-Object Subject -eq $subject | Remove-Item
  Get-ChildItem Cert:\CurrentUser\My | Where-Object Subject -eq $subject | Remove-Item
  Remove-Item $layout, $msix -Recurse -Force -ErrorAction SilentlyContinue
  'removed the Lumen package, its certificate and its files'
  return
}

if (-not $Install) { throw 'Say -Install or -Remove.' }
if (-not (Test-Path $ExePath)) { throw "lumen-panels.exe not found at $ExePath" }
$makeappx = Find-SdkTool 'makeappx.exe'; $signtool = Find-SdkTool 'signtool.exe'
if (-not $makeappx -or -not $signtool) { throw 'The Windows SDK (makeappx, signtool) is needed.' }

Remove-Item $layout -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$layout\Assets" | Out-Null
Copy-Item $ExePath "$layout\lumen-panels.exe"
Copy-Item "$Repo\packaging\Assets\*" "$layout\Assets"
(Get-Content "$Repo\packaging\AppxManifest.xml" -Raw).Replace('@ARCH@', $Arch) | Set-Content "$layout\AppxManifest.xml" -Encoding UTF8

$cert = Get-ChildItem Cert:\CurrentUser\My | Where-Object Subject -eq $subject | Select-Object -First 1
if (-not $cert) {
  $cert = New-SelfSignedCertificate -Type Custom -Subject $subject -KeyUsage DigitalSignature `
    -FriendlyName 'Lumen Test' -CertStoreLocation Cert:\CurrentUser\My `
    -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
}
$cer = Join-Path $env:TEMP 'lumen-test.cer'
Export-Certificate -Cert $cert -FilePath $cer | Out-Null
Import-Certificate -FilePath $cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null

Remove-Item $msix -Force -ErrorAction SilentlyContinue
& $makeappx pack /d $layout /p $msix /nv | Out-Null
& $signtool sign /fd SHA256 /sha1 $cert.Thumbprint $msix | Out-Null
Get-AppxPackage Lumen.Shell -ErrorAction SilentlyContinue | Remove-AppxPackage
Add-AppxPackage $msix
$pkg = Get-AppxPackage Lumen.Shell
"installed $($pkg.PackageFullName)"
"start with: shell:AppsFolder\$($pkg.PackageFamilyName)!LumenPanels"

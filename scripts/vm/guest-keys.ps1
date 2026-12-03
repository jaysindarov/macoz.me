# Hold modifiers, tap keys, keep holding for -hold ms (so the host can take a screenshot), release.
#   guest-keys.ps1 -mods alt -keys tab,tab -hold 4000      (names: alt ctrl shift win, tab esc grave left right m e)
param([string[]]$mods = @("alt"), [string[]]$keys = @("tab"), [int]$hold = 3000, [string]$shot = "")
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class K { [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra); }
"@
$mods = $mods -split ','; $keys = $keys -split ','
$vk = @{ alt=0x12; ctrl=0x11; shift=0x10; win=0x5B; tab=0x09; esc=0x1B; grave=0xC0; left=0x25; right=0x27; up=0x26; down=0x28; m=0x4D; e=0x45; t=0x54 }
foreach ($m in $mods) { [K]::keybd_event($vk[$m], 0, 0, [UIntPtr]::Zero) }
Start-Sleep -Milliseconds 150
foreach ($k in $keys) {
  [K]::keybd_event($vk[$k], 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40
  [K]::keybd_event($vk[$k], 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 250
}
Start-Sleep -Milliseconds $hold
if ($shot -ne "") {
  # Screen as a small JPEG, printed as base64 between markers so the host can decode it
  # (vmshot cannot run while a guest command is in flight).
  Add-Type -AssemblyName System.Drawing
  $bmp = New-Object System.Drawing.Bitmap 1024, 768
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen(0, 0, 0, 0, $bmp.Size)
  $ms = New-Object System.IO.MemoryStream
  $enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' }
  $ep = New-Object System.Drawing.Imaging.EncoderParameters 1
  $ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter ([System.Drawing.Imaging.Encoder]::Quality), 75L
  $bmp.Save($ms, $enc, $ep)
  "SHOT-BEGIN"; [Convert]::ToBase64String($ms.ToArray()); "SHOT-END"
}
[array]::Reverse($mods)
foreach ($m in $mods) { [K]::keybd_event($vk[$m], 0, 2, [UIntPtr]::Zero) }
"keys done"

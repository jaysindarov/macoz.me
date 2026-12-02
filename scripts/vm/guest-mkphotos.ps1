Add-Type -AssemblyName System.Drawing
$d="$env:USERPROFILE\Pictures"; New-Item -ItemType Directory -Force $d | Out-Null
$cols=@('Teal','Orange','Purple')
for($i=0;$i -lt 3;$i++){ $b=New-Object System.Drawing.Bitmap 1600,1000; $g=[System.Drawing.Graphics]::FromImage($b)
$g.Clear([System.Drawing.Color]::FromName($cols[$i])); $f=New-Object System.Drawing.Font('Arial',120)
$g.DrawString("Photo $i",$f,[System.Drawing.Brushes]::White,100,350); $g.Dispose()
if($i -eq 1){$b.Save("$d\p$i.png",[System.Drawing.Imaging.ImageFormat]::Png)}else{$b.Save("$d\p$i.jpg",[System.Drawing.Imaging.ImageFormat]::Jpeg)}; $b.Dispose()}
dir $d | Out-String

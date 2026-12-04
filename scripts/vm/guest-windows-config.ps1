# Edit one key of [windows] in the guest's config.toml:  -Key switcher_hotkey -Value 'alt+tab'
param([string]$Key = "", [string]$Value = "", [switch]$NoPanels)
$p = "$env:APPDATA\Macoz\config.toml"
$t = Get-Content $p -Raw
if ($NoPanels) {
  # The package-installed macoz-panels.exe in the VM is an old build; it rejects newer config
  # sections and resets the file. Keep it off while testing new sections.
  $t = [regex]::Replace($t, '(?s)(\[panels\]\s*enabled = )true', '${1}false')
} elseif ($Key -ne "") {
  if ($Value -notmatch '^(true|false|\d+)$') { $Value = '"' + $Value + '"' }
  $t = [regex]::Replace($t, "(?m)^$Key = .*$", "$Key = $Value")
} else {
  $t = $t -replace 'traffic_lights = false','traffic_lights = true'
  $t = $t -replace 'recolor_titlebars = false','recolor_titlebars = true'
  $t = $t -replace 'corner_top_right = "none"','corner_top_right = "mission_control"'
  $t = $t -replace 'corner_bottom_left = "none"','corner_bottom_left = "launchpad"'
}
Set-Content $p $t
"ok"

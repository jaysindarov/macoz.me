# Print what a UI Automation client (Narrator, Accessibility Insights) sees in a Lumen window:
#   guest-uia.ps1 -Title 'Lumen Settings'
param([string]$Title = 'Lumen Settings')
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::NameProperty), $Title
$win = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
if (-not $win) { 'window not found'; exit 1 }
"WINDOW: $($win.Current.Name) [$($win.Current.ControlType.ProgrammaticName)]"
$kids = $win.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)
foreach ($k in $kids) {
  "  $($k.Current.ControlType.ProgrammaticName.Replace('ControlType.',''))  '$($k.Current.Name)'  focusable=$($k.Current.IsKeyboardFocusable) focus=$($k.Current.HasKeyboardFocus)  rect=$([int]$k.Current.BoundingRectangle.X),$([int]$k.Current.BoundingRectangle.Y)"
}

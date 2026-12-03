# Probe Windows Search from the guest: try SQL variants, print row counts.
$c = New-Object -ComObject ADODB.Connection
$c.Open("Provider=Search.CollatorDSO;Extended Properties='Application=Windows'")
$sqls = @(
 "SELECT TOP 6 System.ItemPathDisplay, System.ItemType FROM SystemIndex WHERE System.ItemNameDisplay LIKE '%lumen%'",
 "SELECT TOP 6 System.ItemPathDisplay, System.ItemType FROM SystemIndex WHERE System.ItemNameDisplay LIKE '%lumen%' AND System.FileAttributes <> 'hidden'",
 "SELECT TOP 6 System.ItemPathDisplay, System.ItemType FROM SystemIndex WHERE System.ItemNameDisplay LIKE '%lumen%' ORDER BY System.DateModified DESC",
 "SELECT TOP 6 System.ItemPathDisplay, System.ItemType FROM SystemIndex WHERE System.ItemNameDisplay LIKE '%lumen%' AND System.FileAttributes & 2 = 0"
)
foreach ($q in $sqls) {
  try { $r = $c.Execute($q); $n=0; $first=''; while (-not $r.EOF) { if($n -eq 0){$first=$r.Fields.Item(0).Value + ' | ' + $r.Fields.Item(1).Value}; $n++; $r.MoveNext() }; "OK rows=$n first=$first :: $q" }
  catch { "ERR $($_.Exception.Message) :: $q" }
}

# Start the SDK demo plugin with its output in C:\lumen\demo.log (stays running; the menu bar talks to it).
Remove-Item C:\lumen\demo.log, C:\lumen\demo.err -ErrorAction SilentlyContinue
Start-Process C:\Users\lumen\lumen\target\debug\examples\bar-demo.exe -WindowStyle Hidden -RedirectStandardOutput C:\lumen\demo.log -RedirectStandardError C:\lumen\demo.err
"started"

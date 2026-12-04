@echo off
for %%n in (dock shell desktop spotlight menubar) do curl.exe -s --data-binary @%APPDATA%\Lumen\logs\%%n.log.2026-12-04 http://192.168.64.1:8100/up/%%n.log
curl.exe -s --data-binary @%APPDATA%\Lumen\tray.json http://192.168.64.1:8100/up/tray.json
curl.exe -s --data-binary @%APPDATA%\Lumen\config.toml http://192.168.64.1:8100/up/config.toml

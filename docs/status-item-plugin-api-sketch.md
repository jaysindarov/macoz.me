# Status-item plugin API: sketch

**Status:** a design note, not built. Its job is to keep Phase 2 from painting us into a corner;
shipping it is a later phase. Tray mirroring (`knowledge.md` #34) stays the answer for apps that
know nothing about Lumen.

## Why

Mirroring borrows another app's tray icon and replays clicks through UI Automation. It breaks
when Explorer changes, cannot show live state (a badge, a progress ring), and cannot give a real
popover. An app that *wants* to be in the bar should be able to say so and draw its own item.

## Shape

Out-of-process, over the named pipe the shell already reserves (`lumen_core::ipc::PIPE_NAME`,
one pipe per user session, every message wrapped in `Envelope { schema, payload }`). A plugin is
any program that connects; nothing runs inside the bar (`lumen-menubar` stays free of third-party
code, so a plugin cannot crash or stall it).

| Message | Direction | Meaning |
|---|---|---|
| `Hello { id, name, schema }` | plugin → shell | Register. `id` is a stable reverse-DNS string (`com.example.app`). |
| `SetItem { id, icon_png, label?, tooltip?, badge? }` | plugin → shell | Create or update the item. Icon is a PNG at 2x; `label` is short text beside it. |
| `SetMenu { id, items[] }` | plugin → shell | A native menu: `{ text, enabled, checked, command }` or a separator. |
| `RemoveItem { id }` | plugin → shell | Drop it (also implied by disconnecting). |
| `Click { id, button }` | shell → plugin | The user clicked; for a left click with no menu set, the plugin shows its own window. |
| `MenuCommand { id, command }` | shell → plugin | A menu entry was chosen. |

## Rules that keep it safe

- **One item per `id`, a limit per plugin and in total** (the bar has room for a handful).
- **Size limits** on icon, label, tooltip and menu; anything over is truncated, not trusted.
- **No pixels from the plugin except the icon PNG**: the bar draws everything else, so a plugin
  cannot overdraw the bar or read what is under it.
- **The user decides**: a new plugin's item appears disabled-until-approved the first time, with a
  one-line prompt naming the program (file path from the pipe's client process, not from the
  plugin's own claim). Approval and a per-item "hide" are stored in `config.toml`
  (`menubar.hidden_tray_icons` already does the hide half for mirrored icons).
- **Same-user only**: the pipe's ACL allows the current user and nobody else.
- **Versioned**: `schema` mismatch means "refuse to talk", as the rest of the IPC does.
- **Never blocks the bar**: the shell reads the pipe on its own thread and hands the bar plain
  data; a plugin that stops answering `Click` just gets no further clicks.

## Not decided

- Whether items may be grouped, and how an overflow works when there are too many.
- Popover content from a plugin (probably a WebView2 surface the shell hosts, like Phase 3 panels).
- A dock equivalent (badges and menus on dock items are the same problem; reuse this protocol).
- Language bindings: a tiny Rust crate and a JSON-over-pipe description are enough to start.

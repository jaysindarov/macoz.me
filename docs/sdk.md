# Lumen bar SDK

Put a status item in the Lumen menu bar, or show your own menu under your app's name, from any
program. It replaces the earlier design sketches (`docs/status-item-plugin-api-sketch.md`).

## What it is

A program connects to the per-user named pipe `\\.\pipe\LumenBar` and exchanges length-prefixed JSON
(`u32` little-endian byte count, then `{"schema":1,"payload":{...}}`). The Rust crate `lumen-sdk`
wraps it; any language that can open a pipe and write JSON can use it. Run the demo:

    cargo run -p lumen-sdk --example bar-demo

## Messages

Plugin to bar (`payload.type`):

| type | fields | meaning |
|---|---|---|
| `hello` | `id`, `name` | first message; `id` is a stable reverse-DNS name (letters, digits, `.`, `-`, `_`, 64 at most) |
| `set_item` | `icon_png` (base64 PNG, 64 KB at most), `label?`, `tooltip?` | create or update your one status item |
| `set_menu` | `items[]` | the menu that opens when the item is clicked |
| `set_app_menu` | `items[]` | the menu shown under your app's name while one of your windows is in front |
| `remove_item` | | drop the item |

A menu line is `{"kind":"item","text":"Open","command":"open","enabled":true,"checked":false}` or
`{"kind":"separator"}`.

Bar to plugin: `welcome {approved}`, `approved`, `refused {reason}`, `click {button}` (item has no
menu), `menu_command {command}`, `app_menu_command {command}`.

## Rules the bar enforces

- **The person decides.** The first time a program connects, Lumen asks (naming the program's file,
  read from the pipe, not from what the plugin claims). Until they say yes the item and menu stay
  hidden. The answer is remembered as `id|program path` in `config.toml` (`menubar.approved_plugins`),
  so another program cannot borrow an approved id. A "no" is not asked again this session.
- **Nothing is trusted.** Anything over the limits is shortened, not rejected: label 16 characters,
  tooltip 120, menu text 60, 30 lines in an item menu and 40 in an app menu, command 64. The icon must
  be a PNG of 64 KB at most. At most 6 plugin items show; at most 16 plugins connect.
- **No pixels but the icon.** The bar draws everything else; a plugin cannot draw over the bar or
  read the screen. No plugin code runs in the bar.
- **Same user only.** The pipe's access list is the current user and SYSTEM; remote clients are refused.
- **Versioned.** A different `schema` is refused.
- **A plugin that stops reading** is cut off after two seconds; it never blocks the bar.
- **Off switch:** `menubar.plugins = false`.

## Limits of v1

- `label` is accepted and stored but not drawn yet (icons only).
- An app menu is found by the connecting process's id, so it shows only for programs that connect
  from the same process that owns the window.
- No grouping or overflow of items beyond the first six.
- No popover content; menus are native Windows menus.
- There are no bindings other than Rust; the JSON description above is the contract.

# Widget SDK — shape (design only, not built)

Phase 3 ships seven built-in widgets. This note fixes the shape a third-party widget would
take so the host does not have to change when it is built. Nothing here is implemented.

## A widget is a folder

```
my-widget/
  widget.json      manifest
  index.html       render target (loaded in a WebView2 off-screen surface)
  icon.png         shown in the Edit mode "add" list
```

```json
{
  "schema": 1,
  "id": "com.example.stocks",
  "name": "Stocks",
  "sizes": ["small", "medium"],
  "entry": "index.html",
  "refresh_seconds": 300,
  "permissions": ["network:api.example.com"],
  "settings": [
    { "key": "symbol", "type": "text", "label": "Ticker", "default": "ACME" }
  ]
}
```

## Rules the host enforces

- **Sizes** are the same S / M / L cells as built-ins (174×150, 356×150, 356×308 logical px).
  The page gets its size and the DPI scale as CSS variables and must not scroll.
- **Permissions are declared, listed to the user when the widget is added, and enforced.** The
  WebView has no network except the hosts under `network:`; no file access; no clipboard.
  A widget that needs location asks for `location:coarse`, and gets coordinates rounded to
  0.1° only after the same opt-in the Weather widget has.
- **Rendering**: the host asks WebView2 for a bitmap (`CapturePreviewAsync` / composition
  capture) at most once per `refresh_seconds` or on an input event, and draws it into the card
  like a built-in. The page is **not** kept alive while the panel is closed.
- **Input**: clicks are forwarded as DOM events; drag-reorder, remove and resize stay with the
  host (Edit mode), so a widget can never trap the pointer.
- **Settings** are described in the manifest and drawn by the host (a small form on the
  card's back, reached from Edit mode), saved in `widgets.json` under the widget id.
- **Failure**: a widget that crashes, times out (2 s to first paint) or exceeds 64 MB shows a
  "Widget unavailable" card with a Remove button. It never takes the panel down.

## Why WebView and not a native plugin

A native DLL runs in the panels process with Lumen's rights. A WebView page cannot. Distribution
is a folder (or a zip) the user drops in `%APPDATA%\Lumen\widgets\`, no installer, no code
signing for the widget itself.

## Open questions (answer when this is built)

- Is WebView2 present on every Windows 11 Home/Pro install we support? (It ships with 11, but the
  Evergreen runtime can be absent on a locked-down image.) The host must treat "absent" as
  "third-party widgets unavailable", not as an error.
- Memory: one WebView2 browser process per widget is too much; measure sharing one environment.


## Update (Phase 8, 2026-12-03): what changed since this sketch

This note assumed WebView2. Lumen no longer uses WebView2 (`knowledge.md` #36 and #42), so a widget
host built on it would reintroduce a runtime, a second UI stack and a per-widget browser process.
The bar SDK (`docs/sdk.md`) shows the cheaper shape: a widget is a program that connects to a pipe
and sends a **PNG per size** plus its manifest; the host draws that bitmap in the card, forwards
clicks as messages, and keeps the same permission, size and failure rules above (a widget that stops
answering gets the "Widget unavailable" card). Nothing of the widget host is built; the manifest and
the rules in this note still stand.

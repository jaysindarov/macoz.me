#!/usr/bin/env python3
"""Build the static website (site/) from docs/site/*.md with no dependencies.
Usage: python3 scripts/build-site.py   (then upload site/ anywhere; GitHub Pages workflow does it)"""
import html, os, re, shutil

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC, OUT = os.path.join(ROOT, "docs/site"), os.path.join(ROOT, "site")
SHOTS = [  # (file, caption)
    ("docs/phase1/06-dock-magnification-and-launch.png", "The dock: magnification, running indicators, launch bounce"),
    ("docs/phase3/01-control-center.png", "Control Center"),
    ("docs/phase4/01-spotlight-results.png", "Spotlight (Ctrl+Space)"),
    ("docs/phase5/04-mission-control.png", "Mission Control"),
    ("docs/phase6/02-settings-appearance.png", "Settings"),
]
CSS = """
:root{color-scheme:light dark;--bg:#fff;--fg:#1d1d1f;--mut:#6e6e73;--acc:#0a84ff;--card:#f5f5f7}
@media(prefers-color-scheme:dark){:root{--bg:#111113;--fg:#f5f5f7;--mut:#a1a1a6;--card:#1c1c1e}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--fg);font:17px/1.55 -apple-system,"Segoe UI",system-ui,sans-serif}
header,main,footer{max-width:820px;margin:0 auto;padding:0 22px}header{display:flex;gap:22px;align-items:center;padding-top:22px;padding-bottom:12px}
header b{font-size:20px;margin-right:auto}a{color:var(--acc);text-decoration:none}a:hover{text-decoration:underline}
h1{font-size:44px;line-height:1.1;letter-spacing:-.02em}h2{margin-top:2em}table{border-collapse:collapse;width:100%;font-size:15px}
td,th{border-bottom:1px solid var(--card);padding:8px 10px;text-align:left;vertical-align:top}th{color:var(--mut);font-weight:600}
code{background:var(--card);padding:1px 6px;border-radius:5px;font-size:.9em}pre{background:var(--card);padding:14px;border-radius:10px;overflow:auto}
pre code{padding:0;background:none}.hero p{font-size:21px;color:var(--mut)}.btn{display:inline-block;background:var(--acc);color:#fff;
padding:12px 22px;border-radius:980px;font-weight:600}.btn.off{background:var(--card);color:var(--mut)}.shots{display:grid;gap:26px;margin:30px 0}
figure{margin:0}figure img{width:100%;border-radius:12px;box-shadow:0 8px 30px rgba(0,0,0,.25)}figcaption{color:var(--mut);font-size:14px;margin-top:8px}
footer{color:var(--mut);font-size:14px;padding-top:40px;padding-bottom:50px}
"""

def inline(t):
    t = html.escape(t, quote=False)
    t = re.sub(r"`([^`]+)`", r"<code>\1</code>", t)
    t = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", t)
    t = re.sub(r"\*([^*]+)\*", r"<em>\1</em>", t)
    def link(m):
        href = m.group(2)
        if href.endswith(".md"): href = href[:-3] + ".html"
        return f'<a href="{href}">{m.group(1)}</a>'
    return re.sub(r"\[([^\]]+)\]\(([^)]+)\)", link, t)

def md(text):
    out, lines, i = [], text.split("\n"), 0
    while i < len(lines):
        l = lines[i]
        if l.startswith("```"):
            j = i + 1; buf = []
            while j < len(lines) and not lines[j].startswith("```"): buf.append(lines[j]); j += 1
            out.append("<pre><code>" + html.escape("\n".join(buf)) + "</code></pre>"); i = j + 1; continue
        m = re.match(r"(#{1,3}) (.*)", l)
        if m: n = len(m.group(1)); out.append(f"<h{n}>{inline(m.group(2))}</h{n}>"); i += 1; continue
        if l.startswith("|"):
            rows = []
            while i < len(lines) and lines[i].startswith("|"): rows.append(lines[i]); i += 1
            cells = [[c.strip() for c in r.strip().strip("|").split("|")] for r in rows if not re.match(r"^\|[\s:|-]+\|$", r)]
            t = "<table><tr>" + "".join(f"<th>{inline(c)}</th>" for c in cells[0]) + "</tr>"
            for r in cells[1:]: t += "<tr>" + "".join(f"<td>{inline(c)}</td>" for c in r) + "</tr>"
            out.append(t + "</table>"); continue
        if re.match(r"\s*([-*]|\d+\.) ", l):
            tag = "ol" if re.match(r"\s*\d+\.", l) else "ul"; items = []
            while i < len(lines) and re.match(r"\s*([-*]|\d+\.) ", lines[i]):
                s = re.sub(r"^\s*([-*]|\d+\.) ", "", lines[i]); i += 1
                while i < len(lines) and lines[i].startswith("   ") and lines[i].strip(): s += " " + lines[i].strip(); i += 1
                items.append(f"<li>{inline(s)}</li>")
            out.append(f"<{tag}>" + "".join(items) + f"</{tag}>"); continue
        if l.strip() == "": i += 1; continue
        buf = [l]; i += 1
        while i < len(lines) and lines[i].strip() and not re.match(r"(#|```|\||\s*([-*]|\d+\.) )", lines[i]): buf.append(lines[i]); i += 1
        out.append("<p>" + inline(" ".join(buf)) + "</p>")
    return "\n".join(out)

def page(title, body, nav_home=False):
    return f"""<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{html.escape(title)}</title><style>{CSS}</style></head><body>
<header><b><a href="index.html" style="color:inherit">Macoz</a></b><a href="faq.html">FAQ</a><a href="limits.html">Limits</a><a href="uninstall.html">Uninstall</a></header>
<main>{body}</main><footer>Macoz is a macOS-inspired desktop for Windows 11. It uses no Apple artwork and is not affiliated with Apple Inc.</footer></body></html>"""

def main():
    shutil.rmtree(OUT, ignore_errors=True); os.makedirs(os.path.join(OUT, "img"))
    for name in sorted(os.listdir(SRC)):
        if not name.endswith(".md"): continue
        text = open(os.path.join(SRC, name), encoding="utf-8").read()
        body = md(text)
        if name == "index.md":
            hero = ('<section class="hero"><h1>macOS look and feel, on Windows 11.</h1>'
                    '<p>A dock, a menu bar, Spotlight, Mission Control and a settings app, built as real Windows programs. '
                    'No cloud, no account. Uninstall puts Windows back exactly as it was.</p>'
                    '<p><a class="btn" href="download.html">Download</a></p></section>')
            figs = ""
            for f, cap in SHOTS:
                dst = "img/" + os.path.basename(f)
                shutil.copy(os.path.join(ROOT, f), os.path.join(OUT, dst))
                figs += f'<figure><img src="{dst}" alt="{html.escape(cap)}" loading="lazy"><figcaption>{html.escape(cap)}</figcaption></figure>'
            body = hero + f'<div class="shots">{figs}</div>' + body.split("</h1>", 1)[-1]
        open(os.path.join(OUT, name[:-3] + ".html"), "w", encoding="utf-8").write(page("Macoz" if name == "index.md" else name[:-3].title() + " - Macoz", body))
    dl = ('<h1>Download</h1><p>The first public build is not released yet. Windows 11 (build 22000 or newer), x64 or ARM64.</p>'
          '<p><span class="btn off">Coming soon</span></p>'
          '<p>Until the installer is code-signed, Windows SmartScreen may say "unknown publisher": choose <em>More info, then Run anyway</em>. '
          'The installer needs no administrator rights.</p>')
    open(os.path.join(OUT, "download.html"), "w", encoding="utf-8").write(page("Download - Macoz", dl))
    print("built", OUT)

main()

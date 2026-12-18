from pathlib import Path as P
import json, base64

d = P(__file__).resolve().parent


def uri(file, kind):
    return (
        "data:" + kind + ";base64," + base64.b64encode((d / file).read_bytes()).decode()
    )


t = json.loads((d / "tokens.json").read_text())
a, c = t["accent"], t["color"]
fonts = "".join(
    '@font-face{font-family:"'
    + name
    + '";src:url('
    + uri(file, "font/woff2")
    + ') format("woff2");font-weight:'
    + wt
    + "}"
    for name, file, wt in [
        ("Archivo", "Archivo-latin.woff2", "100 900"),
        ("JetBrains Mono", "JetBrainsMono-Regular.woff2", "400"),
    ]
)
apps = "".join(
    f'<button data-id="{n}" style="--tone:{color}"><img src="{uri("marks/" + n + ".svg", "image/svg+xml")}" alt="">{n.title()}<code>{color}</code></button>'
    for n, color in a.items()
)
swatches = "".join(
    f'<div><i style="background:{c[k]}"></i>{n}<code>{c[k]}</code></div>'
    for n, k in [
        ("Ground", "surface"),
        ("Panel", "surface.raised"),
        ("Control", "control"),
        ("Strong line", "border.strong"),
        ("Secondary", "text.dim"),
        ("Text", "text"),
    ]
)
states = "".join(
    f'<span class="state" style="--tone:{c[k]}"><i></i>{n}</span>'
    for n, k in [
        ("Playing", "meter.safe"),
        ("Peak", "meter.warn"),
        ("Recording", "rec"),
        ("Solo", "solo"),
    ]
)
(d / "preview.html").write_text(
    (d / "preview.template")
    .read_text()
    .replace("__TOKENS__", (d / "tokens.css").read_text())
    .replace("__FONTS__", fonts)
    .replace("__APPS__", apps)
    .replace("__SWATCHES__", swatches)
    .replace("__STATUS__", states)
)

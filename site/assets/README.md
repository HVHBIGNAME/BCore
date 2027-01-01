# Generated README and Pages graphics

These accessible, self-contained SVGs are generated from `docs/metrics/` and
`docs/parity-live-generation.json` by `python scripts/render_readme.py`.

Keep the JSON evidence and its limitations alongside visual changes. Run
`python scripts/render_readme.py --check` before publishing an updated checkpoint.

`dashboard-desktop.png` and `dashboard-mobile.png` are unedited Chromium
screenshots from the [dashboard check](../../docs/control-api.md#browser-check).
Both show test players on a loopback-only 26.3 instance. The public site
displays these static files without querying the viewer's server.

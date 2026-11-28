pub(super) fn page(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
:root {{
  color-scheme: light dark;
  --bg: #fcfcfb; --text: #0b0b0b; --muted: #5f5e58; --grid: #e1e0d9; --axis: #c3c2b7; --line: #2a78d6;
}}
@media (prefers-color-scheme: dark) {{
  :root {{
    --bg: #1a1a19; --text: #f0efec; --muted: #c3c2b7; --grid: #2c2c2a; --axis: #383835; --line: #3987e5;
  }}
}}
body {{ background: var(--bg); color: var(--text); font: 14px/1.4 system-ui, sans-serif; max-width: 840px; margin: 2rem auto; padding: 0 16px; }}
h2 {{ font-size: 1.1rem; margin: 2.5rem 0 0.5rem; }}
h3 {{ font-size: 0.9rem; font-weight: 500; margin: 0 0 0.25rem; }}
.meta, svg text {{ color: var(--muted); fill: var(--muted); }}
a {{ color: inherit; text-decoration-color: var(--axis); }}
.charts {{ display: grid; grid-template-columns: 1fr 1fr; gap: 1rem 1.5rem; }}
@media (max-width: 600px) {{ .charts {{ grid-template-columns: 1fr; }} }}
table {{ border-collapse: collapse; margin: 0 0 1.25rem; font-size: 0.85rem; width: 100%; }}
td, th {{ padding: 0.2rem 0; border-bottom: 1px solid var(--grid); overflow-wrap: anywhere; }}
th {{ text-align: left; font-weight: 500; }}
tr:has(+ tr.code) td {{ border-bottom: none; }}
summary {{ cursor: pointer; color: var(--muted); }}
pre {{ overflow-x: auto; background: var(--grid); padding: 0.5rem 0.75rem; border-radius: 4px; margin: 0.25rem 0; font-size: 0.8rem; line-height: 1.35; }}
.copies p {{ margin: 0.5rem 0 0; }}
.pair {{ display: grid; grid-template-columns: 1fr 1fr; gap: 0 1rem; }}
.pair > div {{ min-width: 0; }}
.pair pre {{ white-space: pre-wrap; overflow-wrap: anywhere; }}
@media (max-width: 700px) {{ .pair {{ grid-template-columns: 1fr; }} }}
.num {{ text-align: right; padding-left: 1rem; font-variant-numeric: tabular-nums; color: var(--muted); white-space: nowrap; }}
svg {{ width: 100%; height: auto; }}
svg text {{ font-size: 12px; }}
.grid {{ stroke: var(--grid); }}
.axis {{ stroke: var(--axis); }}
path {{ fill: none; stroke: var(--line); stroke-width: 2; stroke-linejoin: round; }}
.tabs {{ display: flex; flex-wrap: wrap; align-items: baseline; gap: 0.25rem 1.25rem; border-bottom: 1px solid var(--grid); margin: 1.5rem 0 0; }}
.tabs input {{ position: absolute; opacity: 0; pointer-events: none; }}
.tabs label {{ cursor: pointer; padding: 0.4rem 0; color: var(--muted); border-bottom: 2px solid transparent; margin-bottom: -1px; }}
.tabs input:checked + label {{ color: var(--text); border-bottom-color: var(--line); }}
.tabs input:focus-visible + label {{ outline: 2px solid var(--line); outline-offset: 2px; }}
.tab-group {{ font-size: 0.75rem; text-transform: uppercase; letter-spacing: 0.05em; color: var(--muted); margin-left: 0.75rem; padding-left: 1.25rem; border-left: 1px solid var(--grid); }}
.count {{ font-size: 0.75rem; font-variant-numeric: tabular-nums; }}
.panel {{ display: none; padding-top: 1rem; }}
.panel > h2:first-child {{ margin-top: 0.5rem; }}
code {{ font-size: 0.8rem; }}
</style>
</head>
<body>
{body}</body>
</html>
"#
    )
}

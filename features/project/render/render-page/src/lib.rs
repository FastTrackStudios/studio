//! A render's statistics as people read them: each file's row of the
//! table as text ([`row`], what the Render window's table and the page
//! both show: File, Length, Peak, True peak, Clips, max LUFS-M, max LUFS-S, LUFS-I,
//! LRA), and the whole render as a page of its own ([`page`]), as REAPER
//! writes one: the table, then for each file its peak waveform with
//! momentary and short-term loudness over time, the integrated loudness and
//! the loudness range, its regions and markers (each shown or hidden), and
//! a readout of time and values under the pointer.

use render::{FileReport, RenderReport, SILENCE};

/// One file's row of the table, as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub file: String,
    pub length: String,
    pub peak: String,
    pub true_peak: String,
    pub clips: String,
    pub max_momentary: String,
    pub max_short_term: String,
    pub integrated: String,
    pub range: String,
}

/// The table's heads, in order.
pub const HEADS: [&str; 9] = [
    "File",
    "Length",
    "Peak",
    "True peak",
    "Clips",
    "Max LUFS-M",
    "Max LUFS-S",
    "LUFS-I",
    "LRA",
];

impl Row {
    /// The cells, in [`HEADS`]' order.
    #[must_use]
    pub fn cells(&self) -> [&str; 9] {
        [
            &self.file,
            &self.length,
            &self.peak,
            &self.true_peak,
            &self.clips,
            &self.max_momentary,
            &self.max_short_term,
            &self.integrated,
            &self.range,
        ]
    }
}

/// `file`'s row: its name (the path's last part), its length, and once
/// it's measured its numbers (dashes until then).
#[must_use]
pub fn row(file: &FileReport) -> Row {
    let name = file.path.rsplit(['/', '\\']).next().unwrap_or(&file.path).to_owned();
    let dash = || "–".to_owned();
    match &file.stats {
        Some(stats) => Row {
            file: name,
            length: length(file.length_s),
            peak: signed(stats.peak_dbfs),
            true_peak: signed(stats.true_peak_dbtp),
            clips: stats.clips.to_string(),
            max_momentary: lufs(stats.max_momentary_lufs),
            max_short_term: lufs(stats.max_short_term_lufs),
            integrated: lufs(stats.integrated_lufs),
            range: format!("{:.1}", stats.range_lu),
        },
        None => Row {
            file: name,
            length: length(file.length_s),
            peak: dash(),
            true_peak: dash(),
            clips: dash(),
            max_momentary: dash(),
            max_short_term: dash(),
            integrated: dash(),
            range: dash(),
        },
    }
}

/// Seconds as `m:ss.mmm`.
#[must_use]
pub fn length(seconds: f64) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", millis / 60_000, millis / 1000 % 60, millis % 1000)
}

/// Decibels with their sign, to one place: `+1.2`, `-0.3`, `-inf`.
#[must_use]
pub fn signed(db: f64) -> String {
    if db <= SILENCE { "-inf".to_owned() } else { format!("{db:+.1}") }
}

/// Loudness to one place: `-14.2`, `-inf`.
#[must_use]
pub fn lufs(lufs: f64) -> String {
    if lufs <= SILENCE { "-inf".to_owned() } else { format!("{lufs:.1}") }
}

/// Text made safe inside HTML.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// What a file's chart is drawn from, as the page's script reads it.
fn chart_data(file: &FileReport) -> serde_json::Value {
    let stats = file.stats.as_ref();
    serde_json::json!({
        "name": row(file).file,
        "length": file.length_s,
        "slice": file.series.slice_s,
        "peaks": file.series.peaks,
        "clipped": file.series.clipped,
        "momentary": file.series.momentary,
        "short_term": file.series.short_term,
        "integrated": stats.map(|stats| stats.integrated_lufs),
        "range": stats.map(|stats| [stats.range_low_lufs, stats.range_low_lufs + stats.range_lu]),
        "range_lu": stats.map(|stats| stats.range_lu),
        "marks": file.marks,
    })
}

/// The whole render as a page of its own, headed by `song` (its name): the
/// format, the table, and a chart for each file.
#[must_use]
pub fn page(report: &RenderReport, song: &str) -> String {
    let rows: String = report
        .files
        .iter()
        .map(|file| {
            let warnings: String = file
                .losses
                .iter()
                .map(|warning| format!("<tr><td colspan=\"{}\">{}</td></tr>\n", HEADS.len(), escaped(warning)))
                .collect();
            format!(
                "<tr>{}</tr>\n{warnings}",
                row(file)
                    .cells()
                    .iter()
                    .map(|cell| format!("<td>{}</td>", escaped(cell)))
                    .collect::<String>()
            )
        })
        .collect();
    let heads: String = HEADS.iter().map(|head| format!("<th>{head}</th>")).collect();
    let charts: String = (0..report.files.len())
        .map(|n| format!("<canvas id=\"chart_{n}\" width=\"800\" height=\"420\"></canvas>\n"))
        .collect();
    let data = serde_json::Value::Array(report.files.iter().map(chart_data).collect());
    // `</` can't end the script early.
    let data = data.to_string().replace("</", "<\\/");
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="UTF-8">
<title>{song_title} · Session Render</title>
<style>
body {{ font-family: system-ui, sans-serif; margin: 16px; color: #111; }}
table {{ border-collapse: collapse; margin: 12px 0; }}
th, td {{ padding: 4px 10px; text-align: right; border-bottom: 1px solid #ddd; }}
th:first-child, td:first-child {{ text-align: left; }}
canvas {{ display: block; margin: 16px 0; max-width: 100%; }}
label {{ margin-right: 16px; }}
#readout {{ font-family: monospace; min-height: 1.4em; }}
</style>
</head>
<body>
<p>Session Render: {song_title}</p>
<p>{format}<br>{status}</p>
<table><thead><tr>{heads}</tr></thead><tbody>
{rows}</tbody></table>
<label><input type="checkbox" id="regions" checked> Regions</label>
<label><input type="checkbox" id="markers" checked> Markers</label>
<div id="readout"></div>
{charts}<script>
const files = {data};
const colors = {{ peak: '#808080', clip: '#d22', m: '#3366cc', s: '#ff9900', i: '#2a9d2a', range: 'rgba(120,200,120,0.18)', region: 'rgba(80,120,200,0.12)', marker: '#6a4' }};
const top_db = 0, low_db = -60, pad = 56;
function clock(t) {{ const ms = Math.round(t * 1000); return Math.floor(ms / 60000) + ':' + String(Math.floor(ms / 1000) % 60).padStart(2, '0') + '.' + String(ms % 1000).padStart(3, '0'); }}
function draw(n, hover) {{
  const f = files[n], canvas = document.getElementById('chart_' + n), ctx = canvas.getContext('2d');
  const w = canvas.width = Math.max(800, window.innerWidth - 48), h = canvas.height;
  const wave = {{ top: 28, h: 140 }}, loud = {{ top: 196, h: h - 220 }};
  const x = t => pad + (w - 2 * pad) * (f.length > 0 ? t / f.length : 0);
  const y = l => loud.top + loud.h * (top_db - Math.max(low_db, Math.min(top_db, l))) / (top_db - low_db);
  ctx.clearRect(0, 0, w, h); ctx.font = '12px system-ui'; ctx.fillStyle = '#111';
  ctx.fillText(f.name, pad, 16);
  const channels = f.peaks.length ? f.peaks[0].length : 1, lane = wave.h / channels;
  // A name only where it fits: inside its region, after the last one drawn.
  let free = -Infinity;
  const fits = (at, end, name) => {{ const wide = ctx.measureText(name).width + 6; if (at < free || (end != null && end - at < wide)) return false; free = at + wide; return true; }};
  if (document.getElementById('regions').checked) for (const m of f.marks) if (m.end_s != null) {{
    ctx.fillStyle = colors.region; ctx.fillRect(x(m.at_s), wave.top, x(m.end_s) - x(m.at_s), h - wave.top - 24);
    if (fits(x(m.at_s), x(m.end_s), m.name)) {{ ctx.fillStyle = '#335'; ctx.fillText(m.name, x(m.at_s) + 3, wave.top + 12); }}
  }}
  for (let c = 0; c < channels; ++c) {{
    const mid = wave.top + lane * (c + 0.5);
    for (let i = 0; i < f.peaks.length; ++i) {{
      const p = f.peaks[i][c], x0 = x(i * f.slice), x1 = Math.max(x0 + 1, x((i + 1) * f.slice));
      const hi = Math.min(1, p[0]), lo = Math.max(-1, p[1]);
      ctx.fillStyle = f.clipped.includes(i) ? colors.clip : colors.peak;
      ctx.fillRect(x0, mid - hi * lane / 2, x1 - x0, Math.max(1, (hi - lo) * lane / 2));
    }}
  }}
  ctx.strokeStyle = '#000'; ctx.strokeRect(pad + 0.5, wave.top + 0.5, w - 2 * pad, wave.h);
  for (let l = top_db; l >= low_db; l -= 6) {{
    ctx.strokeStyle = '#eee'; ctx.beginPath(); ctx.moveTo(pad, y(l) + 0.5); ctx.lineTo(w - pad, y(l) + 0.5); ctx.stroke();
    ctx.fillStyle = '#555'; ctx.fillText(String(l), 8, y(l) + 4);
  }}
  if (f.range) {{ ctx.fillStyle = colors.range; ctx.fillRect(pad, y(f.range[1]), w - 2 * pad, y(f.range[0]) - y(f.range[1])); }}
  if (f.integrated != null) {{ ctx.fillStyle = colors.i; ctx.fillRect(pad, y(f.integrated) - 1, w - 2 * pad, 2); }}
  for (const [key, color] of [['momentary', colors.m], ['short_term', colors.s]]) {{
    ctx.strokeStyle = color; ctx.lineWidth = 1.5; ctx.beginPath();
    f[key].forEach((l, i) => {{ const px = x((i + 1) * f.slice), py = y(l); i ? ctx.lineTo(px, py) : ctx.moveTo(px, py); }});
    ctx.stroke(); ctx.lineWidth = 1;
  }}
  free = -Infinity;
  if (document.getElementById('markers').checked) for (const m of f.marks) if (m.end_s == null) {{
    ctx.strokeStyle = colors.marker; ctx.beginPath(); ctx.moveTo(x(m.at_s) + 0.5, wave.top); ctx.lineTo(x(m.at_s) + 0.5, h - 24); ctx.stroke();
    if (fits(x(m.at_s), null, m.name)) {{ ctx.fillStyle = colors.marker; ctx.fillText(m.name, x(m.at_s) + 3, h - 28); }}
  }}
  ctx.strokeStyle = '#000'; ctx.strokeRect(pad + 0.5, loud.top + 0.5, w - 2 * pad, loud.h);
  ctx.fillStyle = '#111';
  ctx.fillText('LUFS-M', w - pad - 220, 16); ctx.fillStyle = colors.m; ctx.fillRect(w - pad - 240, 10, 16, 3);
  ctx.fillStyle = '#111'; ctx.fillText('LUFS-S', w - pad - 140, 16); ctx.fillStyle = colors.s; ctx.fillRect(w - pad - 160, 10, 16, 3);
  if (f.integrated != null) {{ ctx.fillStyle = '#111'; ctx.fillText('LUFS-I ' + f.integrated.toFixed(1) + (f.range_lu != null ? '  LRA ' + f.range_lu.toFixed(1) : ''), w - pad - 60, 16); }}
  ctx.fillStyle = '#555'; ctx.fillText('0:00.000', pad, h - 6); ctx.fillText(clock(f.length), w - pad - 50, h - 6);
  if (hover != null) {{
    ctx.strokeStyle = '#000'; ctx.beginPath(); ctx.moveTo(hover + 0.5, wave.top); ctx.lineTo(hover + 0.5, h - 24); ctx.stroke();
    const t = Math.max(0, Math.min(f.length, (hover - pad) / (w - 2 * pad) * f.length)), i = Math.min(f.peaks.length - 1, Math.floor(t / f.slice));
    const p = i >= 0 ? f.peaks[i] : [], db = v => v > 0 ? (20 * Math.log10(v)).toFixed(1) : '-inf';
    const peak = p.map(s => db(Math.max(Math.abs(s[0]), Math.abs(s[1])))).join(' / ');
    document.getElementById('readout').textContent = f.name + '  ' + clock(t) + '  peak ' + peak + ' dB  LUFS-M ' + (f.momentary[i] ?? 0).toFixed(1) + '  LUFS-S ' + (f.short_term[i] ?? 0).toFixed(1);
  }}
}}
function all() {{ files.forEach((_, n) => draw(n, null)); }}
files.forEach((_, n) => {{
  const canvas = document.getElementById('chart_' + n);
  canvas.addEventListener('mousemove', e => {{ const r = canvas.getBoundingClientRect(); draw(n, (e.clientX - r.left) * canvas.width / r.width); }});
  canvas.addEventListener('mouseleave', () => draw(n, null));
}});
document.getElementById('regions').addEventListener('change', all);
document.getElementById('markers').addEventListener('change', all);
window.addEventListener('resize', all);
all();
</script>
</body>
</html>
"#,
        song_title = escaped(song),
        format = escaped(&report.format),
        status = escaped(&report.status()),
    )
}

#[cfg(test)]
mod tests;

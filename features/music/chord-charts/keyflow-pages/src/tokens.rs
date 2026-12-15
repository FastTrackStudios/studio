//! Keyflow's look, one set of product tokens (docs/apps.md, "Keyflow"):
//! magenta on near-black tinted toward it, beside Session's blue,
//! Ignition's amber and Signal's green. Values, not CSS variables, so an
//! SVG paint can use them too (Blitz draws no `var()` there), and one
//! sheet ([`sheet`]) made from them.

/// The page behind everything.
pub const DESK: &str = "#0a0609";
/// The sidebar and the bars.
pub const SHEET: &str = "#100a0f";
/// Cards and fields.
pub const SURFACE: &str = "#171016";
/// A card on a card, a pressed row.
pub const SURFACE_2: &str = "#20171e";
/// Hairlines.
pub const RULE: &str = "#33282f";
/// Text, then quieter text.
pub const INK: &str = "#f4eef2";
pub const INK_2: &str = "#c4bac0";
pub const INK_3: &str = "#a39aa0";
/// Keyflow's colour: the current thing, the primary button, the section.
pub const ACCENT: &str = "#e8479a";
pub const ACCENT_HOVER: &str = "#f06bae";
pub const ACCENT_PRESS: &str = "#cf2f84";
/// The accent as a quiet fill behind accent text.
pub const ACCENT_SOFT: &str = "rgba(232,71,154,.16)";
/// Text on an accent fill.
pub const ACCENT_INK: &str = "#1a0510";
pub const OK: &str = "#4ad496";
pub const WARN: &str = "#f4c352";
pub const ERR: &str = "#ff7a6b";
/// The type: the system's, as the other apps.
pub const FONT: &str = "-apple-system, BlinkMacSystemFont, 'Inter', 'Segoe UI', Roboto, sans-serif";

/// Narrower than this is a phone: tabs at the foot, one page at a time.
pub const PHONE_MAX: f64 = 760.0;

/// The sheet every Keyflow screen draws with.
#[must_use]
pub fn sheet() -> String {
    format!(
        r#"
.kf-app {{ position: relative; display: flex; width: 100%; height: 100%; background: {DESK}; color: {INK}; font-family: {FONT}; font-size: 15px; overflow: hidden; }}
.kf-side {{ width: 288px; flex-shrink: 0; display: flex; flex-direction: column; background: {SHEET}; border-right: 1px solid {RULE}; overflow-y: auto; }}
.kf-main {{ flex: 1; min-width: 0; display: flex; flex-direction: column; overflow: hidden; }}
.kf-scroll {{ flex: 1; min-height: 0; overflow-y: auto; padding: 20px 20px 28px; }}
.kf-brand {{ display: flex; align-items: center; gap: 10px; padding: 20px 18px 14px; font-size: 19px; font-weight: 750; letter-spacing: -0.01em; }}
.kf-mark {{ width: 26px; height: 26px; border-radius: 7px; background: {ACCENT}; color: {ACCENT_INK}; display: flex; align-items: center; justify-content: center; font-size: 15px; font-weight: 850; }}
.kf-nav {{ display: flex; flex-direction: column; gap: 2px; padding: 4px 10px 12px; }}
.kf-nav-row {{ display: flex; align-items: center; gap: 10px; height: 38px; padding: 0 10px; border: none; border-radius: 8px; background: transparent; color: {INK_2}; font-size: 15px; font-weight: 600; text-align: left; cursor: pointer; }}
.kf-nav-row[aria-current="page"] {{ background: {ACCENT_SOFT}; color: {ACCENT}; }}
.kf-heading {{ margin: 22px 0 10px; color: {INK_3}; font-size: 12px; font-weight: 700; letter-spacing: 0.08em; text-transform: uppercase; }}
.kf-heading-first {{ margin-top: 0; }}
.kf-side .kf-heading {{ padding: 0 20px; }}
.kf-title {{ margin: 0 0 4px; font-size: 26px; font-weight: 780; letter-spacing: -0.02em; }}
.kf-lede {{ margin: 0 0 18px; color: {INK_2}; font-size: 15px; line-height: 1.45; }}
.kf-card {{ background: {SURFACE}; border: 1px solid {RULE}; border-radius: 14px; padding: 18px; }}
.kf-join {{ border-color: {ACCENT_PRESS}; background: {SURFACE}; }}
.kf-row {{ display: flex; align-items: center; gap: 12px; width: 100%; min-height: 56px; padding: 10px 14px; border: none; border-bottom: 1px solid {RULE}; background: transparent; color: {INK}; text-align: left; cursor: pointer; }}
.kf-row:last-child {{ border-bottom: none; }}
.kf-row[aria-current="true"] {{ background: {ACCENT_SOFT}; }}
.kf-row-main {{ flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px; }}
.kf-row-title {{ font-size: 16px; font-weight: 650; }}
.kf-row-meta {{ color: {INK_3}; font-size: 13px; }}
.kf-num {{ width: 26px; color: {INK_3}; font-size: 14px; font-weight: 650; font-variant-numeric: tabular-nums; }}
.kf-list {{ background: {SURFACE}; border: 1px solid {RULE}; border-radius: 14px; overflow: hidden; }}
.kf-button {{ height: 44px; padding: 0 18px; border: none; border-radius: 10px; background: {ACCENT}; color: {ACCENT_INK}; font-size: 15px; font-weight: 750; cursor: pointer; flex-shrink: 0; }}
.kf-button:hover {{ background: {ACCENT_HOVER}; }}
.kf-button:active {{ background: {ACCENT_PRESS}; }}
.kf-quiet {{ height: 36px; padding: 0 12px; border: 1px solid {RULE}; border-radius: 9px; background: {SURFACE_2}; color: {INK}; font-size: 14px; font-weight: 650; cursor: pointer; flex-shrink: 0; }}
.kf-field {{ flex: 1; min-width: 0; height: 44px; padding: 0 14px; border: 1px solid {RULE}; border-radius: 10px; background: {DESK}; color: {INK}; font-size: 15px; }}
.kf-line {{ display: flex; align-items: center; gap: 10px; }}
.kf-status {{ display: flex; align-items: center; gap: 8px; color: {INK_2}; font-size: 14px; }}
.kf-dot {{ width: 8px; height: 8px; border-radius: 4px; background: {INK_3}; }}
.kf-dot-up {{ background: {OK}; }}
.kf-dot-lost {{ background: {WARN}; }}
.kf-dot-failed {{ background: {ERR}; }}
.kf-error {{ color: {ERR}; font-size: 14px; }}
.kf-offer {{ display: flex; align-items: center; gap: 12px; width: 100%; min-height: 52px; margin-bottom: 8px; padding: 8px 14px; border: 1px solid {RULE}; border-radius: 11px; background: {SURFACE_2}; color: {INK}; text-align: left; cursor: pointer; }}
.kf-now {{ display: flex; flex-direction: column; gap: 4px; }}
.kf-now-song {{ font-size: 20px; font-weight: 750; }}
.kf-section {{ color: {ACCENT}; font-weight: 700; }}
.kf-bar {{ display: flex; align-items: center; gap: 8px; min-height: 56px; padding: 8px 14px; background: {SHEET}; border-bottom: 1px solid {RULE}; }}
.kf-bar-title {{ flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: center; gap: 2px; }}
.kf-bar-song {{ font-size: 16px; font-weight: 720; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; }}
.kf-bar-meta {{ color: {INK_3}; font-size: 13px; }}
.kf-round {{ width: 40px; height: 40px; border: none; border-radius: 20px; background: {SURFACE_2}; color: {INK}; font-size: 18px; font-weight: 700; cursor: pointer; flex-shrink: 0; }}
.kf-tools {{ display: flex; align-items: center; gap: 8px; padding: 8px 14px; background: {SHEET}; border-bottom: 1px solid {RULE}; overflow-x: auto; }}
.kf-chip {{ height: 32px; padding: 0 12px; border: 1px solid {RULE}; border-radius: 16px; background: transparent; color: {INK_2}; font-size: 13px; font-weight: 650; cursor: pointer; flex-shrink: 0; white-space: nowrap; }}
.kf-chip[aria-pressed="true"] {{ border-color: {ACCENT}; background: {ACCENT_SOFT}; color: {ACCENT}; }}
.kf-key {{ min-width: 64px; text-align: center; font-size: 14px; font-weight: 750; font-variant-numeric: tabular-nums; }}
.kf-spacer {{ flex: 1; }}
.kf-chart {{ flex: 1; min-height: 0; overflow-y: auto; background: {DESK}; }}
.kf-empty {{ flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px; padding: 32px; color: {INK_2}; text-align: center; }}
.kf-tabs {{ position: absolute; left: 0; right: 0; bottom: 0; display: flex; height: 64px; padding-bottom: 6px; background: {SHEET}; border-top: 1px solid {RULE}; }}
.kf-tab {{ flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 3px; border: none; background: transparent; color: {INK_3}; font-size: 12px; font-weight: 650; cursor: pointer; }}
.kf-tab-icon {{ font-size: 18px; }}
.kf-tab[aria-current="page"] {{ color: {ACCENT}; }}
.kf-phone .kf-main {{ padding-bottom: 64px; }}
"#
    )
}

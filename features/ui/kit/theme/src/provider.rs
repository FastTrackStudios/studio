//! The theme provider the screens are drawn under: a theme's tokens as CSS
//! variables on a root element, and the context a widget reads them from.
//!
//! Copied from architect-ui (FastTrackStudios/architect 7e36656,
//! `features/ui/architect-ui/src/theme/runtime.rs`), which the rewrite does
//! not depend on. Left out: `ThemeSwitcher` (it needs architect-ui's
//! components) and everything on architect-theme (`ThemeStoreProvider`,
//! `from_resolved`, the built-in presets, `theme_preset`, `theme_presets`).

use dioxus::prelude::*;

use std::fmt::Write as _;


const SHADOW_KEYS: [&str; 6] = [
    "shadow-color",
    "shadow-opacity",
    "shadow-blur",
    "shadow-spread",
    "shadow-offset-x",
    "shadow-offset-y",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    #[must_use]
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeToken {
    pub key: String,
    pub value: String,
}

impl ThemeToken {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeStyle {
    pub tokens: Vec<ThemeToken>,
}

impl ThemeStyle {
    pub fn new(tokens: impl IntoIterator<Item = ThemeToken>) -> Self {
        Self {
            tokens: tokens.into_iter().collect(),
        }
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.tokens
            .iter()
            .find(|token| token.key == key)
            .map(|token| token.value.as_str())
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        let value = value.into();

        if let Some(token) = self.tokens.iter_mut().find(|token| token.key == key) {
            token.value = value;
        } else {
            self.tokens.push(ThemeToken::new(key, value));
        }
    }

    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.set(key, value);
        self
    }

    #[must_use]
    pub fn css_variables(&self) -> String {
        let mut css = String::new();

        for token in &self.tokens {
            if !token.value.trim().is_empty() {
                css.push_str("--");
                css.push_str(&token.key);
                css.push_str(": ");
                css.push_str(&token.value);
                css.push(';');
            }
        }

        append_tailwind_alias_variables(&mut css, self);
        append_shadow_variables(&mut css, self);
        css
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeStyles {
    pub light: ThemeStyle,
    pub dark: ThemeStyle,
}

impl ThemeStyles {
    #[must_use]
    pub const fn active(&self, mode: ThemeMode) -> &ThemeStyle {
        match mode {
            ThemeMode::Light => &self.light,
            ThemeMode::Dark => &self.dark,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemePreset {
    pub name: String,
    pub label: String,
    pub styles: ThemeStyles,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeState {
    pub mode: ThemeMode,
    pub preset: String,
    pub styles: ThemeStyles,
}

impl ThemeState {
    #[must_use]
    pub fn new(preset: ThemePreset, mode: ThemeMode) -> Self {
        Self {
            mode,
            preset: preset.name,
            styles: preset.styles,
        }
    }

    #[must_use]
    pub const fn active_style(&self) -> &ThemeStyle {
        self.styles.active(self.mode)
    }

    pub const fn set_mode(&mut self, mode: ThemeMode) {
        self.mode = mode;
    }

    pub fn set_preset(&mut self, preset: ThemePreset) {
        self.preset = preset.name;
        self.styles = preset.styles;
    }

    pub fn set_token(&mut self, mode: ThemeMode, key: impl Into<String>, value: impl Into<String>) {
        match mode {
            ThemeMode::Light => self.styles.light.set(key, value),
            ThemeMode::Dark => self.styles.dark.set(key, value),
        }
    }
}

#[derive(Clone, Copy)]
pub struct ThemeContext {
    pub state: Signal<ThemeState>,
}

#[derive(Props, Clone, PartialEq)]
pub struct ThemeProviderProps {
    pub state: Signal<ThemeState>,
    #[props(default = false)]
    pub allow_layout_scale: bool,
    #[props(default)]
    pub class: String,
    pub children: Element,
}

#[component]
pub fn ThemeProvider(props: ThemeProviderProps) -> Element {
    use_context_provider(|| ThemeContext { state: props.state });

    let state = (props.state)();
    let style = theme_style_attribute(&state.styles, state.mode, props.allow_layout_scale);
    let mode = state.mode.as_str();

    rsx! {
        ThemeRuntimeStyle {}
        div {
            class: crate::cn::merge_slice(&["fts-theme-root min-h-full", props.class.as_str()]),
            "data-theme-mode": mode,
            style,
            {props.children}
        }
    }
}

#[derive(Props, Clone, PartialEq)]
pub struct ThemeScopeProps {
    pub styles: ThemeStyles,
    #[props(default)]
    pub mode: Option<ThemeMode>,
    #[props(default = false)]
    pub allow_layout_scale: bool,
    #[props(default)]
    pub class: String,
    pub children: Element,
}

#[component]
pub fn ThemeScope(props: ThemeScopeProps) -> Element {
    let inherited = try_consume_context::<ThemeContext>();
    let inherited_mode = inherited
        .as_ref()
        .map_or(ThemeMode::Light, |context| (context.state)().mode);
    let mode = props.mode.unwrap_or(inherited_mode);
    let style = theme_style_attribute(&props.styles, mode, props.allow_layout_scale);

    rsx! {
        div {
            class: crate::cn::merge_slice(&["fts-theme-scope", props.class.as_str()]),
            "data-theme-mode": mode.as_str(),
            style,
            {props.children}
        }
    }
}

#[component]
pub fn ThemeRuntimeStyle() -> Element {
    rsx! {
        document::Style {
            r#"
                .fts-theme-root,
                .fts-theme-scope {{
                    font-family: var(--default-font-family, var(--font-sans));
                    letter-spacing: var(--letter-spacing, 0);
                }}

                .fts-theme-root *,
                .fts-theme-scope * {{
                    letter-spacing: inherit;
                }}

                .fts-theme-root .font-serif,
                .fts-theme-scope .font-serif {{
                    font-family: var(--font-serif);
                }}

                .fts-theme-root .font-mono,
                .fts-theme-scope .font-mono {{
                    font-family: var(--font-mono);
                }}

                .fts-theme-root .shadow-xs,
                .fts-theme-scope .shadow-xs {{
                    box-shadow: var(--shadow-xs) !important;
                }}

                .fts-theme-root .shadow-sm,
                .fts-theme-scope .shadow-sm {{
                    box-shadow: var(--shadow-sm) !important;
                }}

                .fts-theme-root .shadow-md,
                .fts-theme-scope .shadow-md {{
                    box-shadow: var(--shadow-md) !important;
                }}

                .fts-theme-root .shadow-lg,
                .fts-theme-scope .shadow-lg {{
                    box-shadow: var(--shadow-lg) !important;
                }}
            "#
        }
    }
}

#[must_use]
pub fn use_theme() -> ThemeContext {
    use_context::<ThemeContext>()
}

#[must_use]
pub fn default_theme_state() -> ThemeState {
    ThemeState::new(default_theme_preset(), ThemeMode::Light)
}

fn theme_style_attribute(
    styles: &ThemeStyles,
    mode: ThemeMode,
    allow_layout_scale: bool,
) -> String {
    let mut style = styles.active(mode).css_variables();
    let color_scheme = if mode.is_dark() { "dark" } else { "light" };

    if !allow_layout_scale {
        push_css_var(&mut style, "spacing", "0.25rem");
    }

    style.push_str("color-scheme: ");
    style.push_str(color_scheme);
    style.push(';');
    style.push_str("color: var(--foreground); background-color: var(--background);");
    style
}

fn append_tailwind_alias_variables(css: &mut String, style: &ThemeStyle) {
    if let Some(font_sans) = style.get("font-sans") {
        push_css_var(css, "default-font-family", font_sans);
    }

    if let Some(font_mono) = style.get("font-mono") {
        push_css_var(css, "default-mono-font-family", font_mono);
    }

    if let Some(radius) = style.get("radius") {
        push_css_var(css, "radius-sm", &format!("calc({radius} - 4px)"));
        push_css_var(css, "radius-md", &format!("calc({radius} - 2px)"));
        push_css_var(css, "radius-lg", radius);
        push_css_var(css, "radius-xl", &format!("calc({radius} + 4px)"));
        push_css_var(css, "radius-2xl", &format!("calc({radius} + 8px)"));
        push_css_var(css, "radius-3xl", &format!("calc({radius} + 12px)"));
    }

    if let Some(letter_spacing) = style.get("letter-spacing") {
        push_css_var(css, "tracking-tight", letter_spacing);
        push_css_var(css, "tracking-normal", letter_spacing);
        push_css_var(css, "tracking-wide", letter_spacing);
    }
}

fn append_shadow_variables(css: &mut String, style: &ThemeStyle) {
    if !SHADOW_KEYS.iter().all(|key| style.get(key).is_some()) {
        return;
    }

    let color = style.get("shadow-color").unwrap_or("oklch(0 0 0)");
    let opacity = style.get("shadow-opacity").unwrap_or("0.1");
    let blur = style.get("shadow-blur").unwrap_or("3px");
    let spread = style.get("shadow-spread").unwrap_or("0px");
    let x = style.get("shadow-offset-x").unwrap_or("0px");
    let y = style.get("shadow-offset-y").unwrap_or("1px");

    let color_half = format!("color-mix(in oklab, {color} calc({opacity} * 50%), transparent)");
    let color_full = format!("color-mix(in oklab, {color} calc({opacity} * 100%), transparent)");

    // `write!` into `css` rather than `push_str(&format!(..))`: same
    // output, one fewer temporary `String` per line. Writing to a
    // `String` is infallible, so the result is discarded.
    let _ = write!(css, "--shadow-xs: {x} {y} {blur} {spread} {color_half};");
    let _ = write!(
        css,
        "--shadow-sm: {x} {y} {blur} {spread} {color_full}, {x} 1px 2px -1px {color_full};"
    );
    let _ = write!(
        css,
        "--shadow-md: {x} {y} {blur} {spread} {color_full}, {x} 2px 4px -1px {color_full};"
    );
    let _ = write!(
        css,
        "--shadow-lg: {x} {y} {blur} {spread} {color_full}, {x} 4px 6px -1px {color_full};"
    );
}

fn push_css_var(css: &mut String, key: &str, value: &str) {
    if value.trim().is_empty() {
        return;
    }

    css.push_str("--");
    css.push_str(key);
    css.push_str(": ");
    css.push_str(value);
    css.push(';');
}

#[must_use]
pub fn default_theme_preset() -> ThemePreset {
    // architect-ui took the preset from architect-theme's built-in registry;
    // the kit has none, so the tokens are empty and THEME_CSS supplies them.
    ThemePreset {
        name: "default".to_owned(),
        label: "Default".to_owned(),
        styles: ThemeStyles {
            light: ThemeStyle::new([]),
            dark: ThemeStyle::new([]),
        },
    }
}

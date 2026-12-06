//! Session color schemes shared by the desktop and terminal clients.
use serde::Deserialize;
use std::{collections::BTreeMap, env, fs, sync::LazyLock, time::Duration};

pub const COPY_FLASH: Duration = Duration::from_millis(200);

type Rgb = [u8; 3];

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum Scheme {
    Lagoon,
    Plum,
    TokyoNight,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Light,
    Dark,
}

#[derive(Default, Deserialize)]
struct Accents {
    light: Option<Rgb>,
    dark: Option<Rgb>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub scheme: Option<Scheme>,
    pub mode: Option<Mode>,
    accents: BTreeMap<Scheme, Accents>,
}

pub static THEMES: LazyLock<ThemeConfig> = LazyLock::new(|| {
    env::var_os("SNEPIT_THEME_CONFIG")
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
});

impl ThemeConfig {
    pub fn accent(&self, scheme: Scheme, mode: Mode) -> Rgb {
        let custom = self.accents.get(&scheme).and_then(|a| match mode {
            Mode::Light => a.light,
            Mode::Dark => a.dark,
        });
        custom.unwrap_or(match (scheme, mode) {
            (Scheme::Lagoon, Mode::Light) => [0, 95, 89],
            (Scheme::Lagoon, Mode::Dark) => [105, 224, 202],
            (Scheme::Plum, Mode::Light) => [129, 43, 99],
            (Scheme::Plum, Mode::Dark) => [248, 164, 201],
            (Scheme::TokyoNight, Mode::Light) => [46, 75, 154],
            (Scheme::TokyoNight, Mode::Dark) => [145, 179, 255],
        })
    }
}

impl Mode {
    pub fn selection(self) -> Rgb {
        match self {
            Self::Light => [219; 3],
            Self::Dark => [55; 3],
        }
    }
}

impl Scheme {
    pub const ALL: [Self; 3] = [Self::Lagoon, Self::Plum, Self::TokyoNight];
    pub fn name(self) -> &'static str {
        match self {
            Self::Lagoon => "Lagoon",
            Self::Plum => "Plum",
            Self::TokyoNight => "Tokyo Night",
        }
    }
}

#[cfg(test)]
#[test]
fn overrides_apply_only_to_the_configured_variant() {
    let config: ThemeConfig = serde_json::from_str(
        r#"{"scheme":"tokyo-night","mode":"light","accents":{"tokyo-night":{"light":[12,34,56]}}}"#,
    )
    .unwrap();
    assert!(config.scheme == Some(Scheme::TokyoNight) && config.mode == Some(Mode::Light));
    assert_eq!(config.accent(Scheme::TokyoNight, Mode::Light), [12, 34, 56]);
    assert_eq!(
        config.accent(Scheme::TokyoNight, Mode::Dark),
        ThemeConfig::default().accent(Scheme::TokyoNight, Mode::Dark)
    );
}

//! the `[appearance]` table of the settings file.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct AppearanceSettings {
    /// `system` follows the Windows display language; otherwise a `locales/<tag>/` folder name.
    pub language: String,
    pub theme: Theme,
    pub adapt: bool,
    pub shape: Shape,
    pub size: Size,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            language: crate::i18n::SYSTEM.into(),
            theme: Theme::default(),
            adapt: true,
            shape: Shape::default(),
            size: Size::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    #[default]
    Notch,
    Island,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Small,
    #[default]
    Normal,
    Large,
}

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Self::Small => 0.9,
            Self::Normal => 1.0,
            Self::Large => 1.15,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
    Graphite,
    Night,
    Forest,
    Sand,
    Teal,
    Orange,
    Purple,
    FrostedDark,
    FrostedLight,
    ClearGlass,
    SmokedGlass,
    ObsidianGlass,
    SapphireGlass,
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[appearance]
# Language: \"system\" follows the Windows display language, or a tag such as \"en\" or \"tr\".
language = \"system\"
# Theme: \"system\" follows Windows, \"light\", \"dark\"; tinted \"graphite\", \"night\", \"forest\", \"sand\";
# dark with a color \"teal\", \"orange\", \"purple\"; glass over a blurred backdrop (Windows 11) \"frosted-dark\",
# \"frosted-light\", \"clear-glass\", \"smoked-glass\", \"obsidian-glass\", \"sapphire-glass\".
# Applies to the island and settings window.
theme = \"system\"
# Backdrop adaptation: the island lightens slightly on a matching backdrop (darkens in light theme).
adapt = true
# Shape: \"notch\" attached to the top edge of the screen, \"island\" floating below it.
shape = \"notch\"
# Size: \"small\" 90%, \"normal\", \"large\" 115%; everything scales, text included.
size = \"normal\"
";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, default_file, parse, write};

    #[test]
    fn adapt_defaults_on_and_round_trips() {
        assert!(parse("").unwrap().appearance.adapt);
        assert!(
            !parse(
                "[appearance]
adapt = false"
            )
            .unwrap()
            .appearance
            .adapt
        );
        let mut s = Settings::default();
        s.appearance.adapt = false;
        let text = write(&default_file(), None, &s);
        assert!(text.contains("adapt = false") && text.contains("# Backdrop adaptation"));
    }

    #[test]
    fn theme_round_trips() {
        assert_eq!(parse("[appearance]\ntheme = \"dark\"").unwrap().appearance.theme, Theme::Dark);
        let mut s = Settings::default();
        s.appearance.theme = Theme::Light;
        let text = write(&default_file(), None, &s);
        assert!(text.contains("theme = \"light\"") && text.contains("# Theme:"));
        assert_eq!(parse(&text), Ok(s));
        let mut s = Settings::default();
        s.appearance.theme = Theme::Night;
        let text = write(&default_file(), None, &s);
        assert!(text.contains("theme = \"night\""));
        assert_eq!(parse(&text), Ok(s));
        let mut s = Settings::default();
        s.appearance.theme = Theme::FrostedDark;
        let text = write(&default_file(), None, &s);
        assert!(text.contains("theme = \"frosted-dark\""));
        assert_eq!(parse(&text), Ok(s));
    }

    #[test]
    fn shape_and_size_round_trip() {
        let old = parse("[appearance]\ntheme = \"dark\"").unwrap().appearance;
        assert_eq!((old.shape, old.size), (Shape::Notch, Size::Normal));
        let mut s = Settings::default();
        s.appearance.shape = Shape::Island;
        s.appearance.size = Size::Large;
        let text = write(&default_file(), None, &s);
        assert!(text.contains("shape = \"island\"") && text.contains("size = \"large\"") && text.contains("# Shape:"));
        assert_eq!(parse(&text), Ok(s));
    }
}

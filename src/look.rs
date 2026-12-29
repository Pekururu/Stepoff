//! The interface colours: the palettes of Betterest Inventory, or three colours
//! of the user's own. Every other shade is mixed from those three.
use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    #[default]
    Amber,
    Olive,
    Steel,
    Violet,
    Mono,
    Custom,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Colors {
    pub background: Rgb,
    pub accent: Rgb,
    pub text: Rgb,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FontScale {
    Small,
    #[default]
    Normal,
    Large,
    Extra,
}

impl FontScale {
    pub const ALL: [Self; 4] = [Self::Small, Self::Normal, Self::Large, Self::Extra];

    pub fn factor(self) -> f32 {
        match self {
            Self::Small => 0.90,
            Self::Normal => 1.00,
            Self::Large => 1.15,
            Self::Extra => 1.25,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "90%",
            Self::Normal => "100%",
            Self::Large => "115%",
            Self::Extra => "125%",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UiFont {
    #[default]
    Inter,
    System,
    Mono,
}

impl UiFont {
    pub const ALL: [Self; 3] = [Self::Inter, Self::System, Self::Mono];

    pub fn label(self) -> &'static str {
        match self {
            Self::Inter => "Inter",
            Self::System => "System",
            Self::Mono => "Monospace",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Look {
    pub palette: Palette,
    pub custom: Colors,
    pub font_scale: FontScale,
    pub ui_font: UiFont,
}

impl Palette {
    pub const ALL: [Self; 6] = [
        Self::Amber,
        Self::Olive,
        Self::Steel,
        Self::Violet,
        Self::Mono,
        Self::Custom,
    ];
}

impl Default for Colors {
    fn default() -> Self {
        Look::preset(Palette::Amber)
    }
}

impl Look {
    fn preset(palette: Palette) -> Colors {
        let (background, accent, text) = match palette {
            Palette::Amber | Palette::Custom => (0x141718, 0xffb547, 0xe6e9e8),
            Palette::Olive => (0x151810, 0xafc45b, 0xe6e8dc),
            Palette::Steel => (0x11161d, 0x66b2f2, 0xe3e9f0),
            Palette::Violet => (0x16141c, 0xb897f4, 0xe9e6ef),
            Palette::Mono => (0x121212, 0xd9d9d9, 0xebebeb),
        };
        let rgb = |hex: u32| [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8];
        Colors {
            background: rgb(background),
            accent: rgb(accent),
            text: rgb(text),
        }
    }

    pub fn colors(&self) -> Colors {
        self.of(self.palette)
    }

    /// What `palette` looks like with the user's own colours.
    pub fn of(&self, palette: Palette) -> Colors {
        match palette {
            Palette::Custom => self.custom,
            _ => Self::preset(palette),
        }
    }
}

pub fn load() -> Result<Look, String> {
    crate::persistence::load(&crate::persistence::config_path("look.toml")?)
}

pub fn save(look: &Look) -> Result<(), String> {
    let path = crate::persistence::config_path("look.toml")?;
    let _lock = crate::persistence::lock(&path)?;
    crate::persistence::save(&path, look)
}

pub fn mix(from: Rgb, to: Rgb, part: f32) -> Rgb {
    std::array::from_fn(|index| {
        let (from, to) = (f32::from(from[index]), f32::from(to[index]));
        (from + (to - from) * part).round() as u8
    })
}

/// Contrast ratio as WCAG defines it, from 1 (the same) to 21.
pub fn contrast(left: Rgb, right: Rgb) -> f32 {
    let luminance = |color: Rgb| {
        let [red, green, blue] = color.map(|channel| {
            let value = f32::from(channel) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
    };
    let (left, right) = (luminance(left), luminance(right));
    left.max(right) / left.min(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_readable() {
        assert!((contrast([0; 3], [255; 3]) - 21.0).abs() < 0.01);
        for palette in Palette::ALL {
            let colors = Look::preset(palette);
            assert!(contrast(colors.background, colors.text) > 7.0);
            assert!(contrast(colors.background, colors.accent) > 4.5);
        }
    }
}

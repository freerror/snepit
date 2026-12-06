//! Session color schemes shared by the desktop and terminal clients.
use std::time::Duration;

pub const COPY_FLASH: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Lagoon,
    Plum,
    TokyoNight,
}

pub struct Palette {
    pub canvas: [u8; 3],
    pub panel: [u8; 3],
    pub ink: [u8; 3],
    pub accent: [u8; 3],
    pub selection: [u8; 3],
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
    pub fn palette(self) -> Palette {
        match self {
            Self::Lagoon => Palette {
                canvas: [12, 31, 40],
                panel: [23, 48, 60],
                ink: [225, 246, 243],
                accent: [105, 224, 202],
                selection: [32, 93, 102],
            },
            Self::Plum => Palette {
                canvas: [36, 23, 43],
                panel: [54, 35, 60],
                ink: [255, 234, 248],
                accent: [248, 164, 201],
                selection: [110, 58, 100],
            },
            Self::TokyoNight => Palette {
                canvas: [26, 27, 38],
                panel: [36, 40, 59],
                ink: [192, 202, 245],
                accent: [122, 162, 247],
                selection: [51, 70, 124],
            },
        }
    }
}

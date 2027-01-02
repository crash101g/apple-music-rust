//! Liquid Glass design tokens and responsive layout metrics.
//!
//! Colors used by genres belong to the content layer. Interface state uses
//! `SYSTEM_BLUE`, replaced by the color of the song while one is in the player,
//! and raised glass is tinted with it too (see `song_tone`).

use std::cell::Cell;

use am_config::{DesignStyle, GlassClarity, InterfaceStyle};
use rust_glass::prelude::*;

pub mod colors {
    use super::Color;

    pub const SYSTEM_BLUE: Color = Color::hex(0x007AFF);
    pub const DANGER: Color = Color::hex(0xFF3B30);
    /// The heart of a favourite: red whatever the cover of the song.
    pub const FAVOURITE: Color = Color::hex(0xFF3B30);

    pub const GLASS_LIGHT: Color = Color::rgba(1.0, 1.0, 1.0, 0.55);
    pub const GLASS_DARK: Color = Color::rgba(30.0 / 255.0, 30.0 / 255.0, 32.0 / 255.0, 0.45);
    pub const GLASS_CONTROL: Color = Color::rgba(120.0 / 255.0, 120.0 / 255.0, 128.0 / 255.0, 0.24);
    pub const GLASS_LENS: Color = Color::rgba(1.0, 1.0, 1.0, 0.75);
    pub const GLASS_DIVIDER: Color = Color::rgba(60.0 / 255.0, 60.0 / 255.0, 67.0 / 255.0, 0.18);

    pub const CANVAS: Color = Color::hex(0xFFFFFF);
    pub const CANVAS_DARK: Color = Color::hex(0x1C1C1E);
    pub const CANVAS_GROUPED: Color = Color::hex(0xF2F2F7);
    pub const CANVAS_GROUPED_DARK: Color = Color::hex(0x2C2C2E);
    pub const ACTION_BLACK: Color = Color::hex(0x000000);

    pub const LABEL: Color = Color::hex(0x000000);
    pub const LABEL_DARK: Color = Color::hex(0xFFFFFF);
    pub const LABEL_SECONDARY: Color = Color::rgba(60.0 / 255.0, 60.0 / 255.0, 67.0 / 255.0, 0.60);
    pub const LABEL_SECONDARY_DARK: Color = Color::rgba(1.0, 1.0, 1.0, 0.62);
    pub const LABEL_ON_COLOR: Color = Color::hex(0xFFFFFF);

    // Window frame and sidebar.
    pub const SIDEBAR: Color = Color::hex(0xE8E8ED);
    pub const SIDEBAR_DARK: Color = Color::hex(0x2A2A2E);
    pub const SEPARATOR: Color = Color::hex(0xD1D1D6);
    pub const SEPARATOR_DARK: Color = Color::hex(0x3A3A3E);
    pub const SELECTION: Color = Color::hex(0xD6D6DC);
    pub const SELECTION_DARK: Color = Color::hex(0x45454B);
    pub const TEXT: Color = Color::hex(0x202027);
    pub const TEXT_SECONDARY: Color = Color::hex(0x777780);

    // Content palette: never use these values for interface state.
    pub const CONTENT_YELLOW: Color = Color::hex(0xE6B800);
    pub const CONTENT_OLIVE: Color = Color::hex(0xC9C000);
    pub const CONTENT_PINK: Color = Color::hex(0xF0507F);
    pub const CONTENT_BLUE: Color = Color::hex(0x5B86F0);
    pub const CONTENT_ORANGE: Color = Color::hex(0xE08A1E);
    pub const CONTENT_GREEN: Color = Color::hex(0x10C070);
    pub const CONTENT_CORAL: Color = Color::hex(0xEA5A3C);
    pub const CONTENT_MAGENTA: Color = Color::hex(0xE8308A);
    pub const CONTENT_PURPLE: Color = Color::hex(0x8C6EE0);

    pub fn label(dark: bool) -> Color {
        crate::song_tone::text(if dark { LABEL_DARK } else { LABEL })
    }

    pub fn secondary(dark: bool) -> Color {
        crate::song_tone::text(if dark {
            LABEL_SECONDARY_DARK
        } else {
            LABEL_SECONDARY
        })
    }

    pub fn canvas(dark: bool) -> Color {
        crate::song_tone::canvas(if dark { CANVAS_DARK } else { CANVAS }, dark)
    }

    pub fn grouped(dark: bool) -> Color {
        crate::song_tone::surface(if dark {
            CANVAS_GROUPED_DARK
        } else {
            CANVAS_GROUPED
        })
    }
}

pub mod spacing {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 20.0;
    pub const XXL: f32 = 32.0;
}

pub mod rounded {
    pub const TILE: f32 = 20.0;
    pub const COVER: f32 = 10.0;
    pub const SMALL_COVER: f32 = 6.0;
}

pub mod typography {
    pub const TITLE_LARGE: f32 = 34.0;
    pub const SUBTITLE: f32 = 22.0;
    pub const TILE_LABEL: f32 = 20.0;
    pub const META: f32 = 14.0;
    pub const BODY: f32 = 17.0;
    pub const BUTTON: f32 = 22.0;
}

thread_local! {
    /// The style chosen in Settings, for the thread that draws.
    static STYLE: Cell<DesignStyle> = const { Cell::new(DesignStyle::LiquidGlass) };
    /// The look of the sidebar and of the player bar.
    static INTERFACE: Cell<InterfaceStyle> = const { Cell::new(InterfaceStyle::Classic) };
}

/// Draws every material made from now on in this style.
pub fn set_style(style: DesignStyle) {
    STYLE.set(style);
}

/// Lays out every frame made from now on in this look.
pub fn set_interface(style: InterfaceStyle) {
    INTERFACE.set(style);
}

/// Whether the sidebar and the player bar follow Music on macOS 27.
pub fn golden() -> bool {
    INTERFACE.get() == InterfaceStyle::Golden
}

pub fn solid() -> bool {
    STYLE.get() == DesignStyle::Solid
}

/// The setting of rust-glass for how much shows through, 0 clear and 1 tinted.
pub fn glass_tint(clarity: GlassClarity) -> f32 {
    match clarity {
        GlassClarity::Clear => 0.05,
        GlassClarity::Standard => Theme::DEFAULT_GLASS_TINT,
        GlassClarity::Tinted => 0.95,
    }
}

/// `glass` without the liquid look: flat edges for frosted glass, and no
/// glass at all for the solid style.
fn styled(glass: Material, dark: bool) -> Material {
    let flat = Material {
        refraction: 0.0,
        outer_refraction: 0.0,
        pinch: 0.0,
        dispersion: 0.0,
        magnify: 1.0,
        rim: glass.rim * 0.3,
        light_spill: 0.0,
        inner_glow: 0.0,
        ..glass
    };
    match STYLE.get() {
        DesignStyle::LiquidGlass => glass,
        DesignStyle::Frosted => flat,
        DesignStyle::Solid => {
            let base = if dark {
                colors::CANVAS_GROUPED_DARK
            } else {
                colors::CANVAS_GROUPED
            };
            // The tint laid over the page gives the color it had as glass.
            let fill = glass
                .tint
                .map_or(base, |tint| base.lerp(tint.alpha(1.0), tint.a * 0.5));
            Material {
                blur: 0.0,
                rim: 0.0,
                dark_edge: 0.12,
                edge_sides: 0.0,
                inner_shadow: 0.0,
                saturation: 1.0,
                tint: Some(fill),
                tint_follow: 0.0,
                glass_tint_response: 0.0,
                ..flat
            }
        }
    }
}

/// Selections and knobs sit on top of their own labels: they keep letting
/// them through, and only stop bending them.
pub fn moving(glass: Material) -> Material {
    if STYLE.get() == DesignStyle::LiquidGlass {
        return glass;
    }
    Material {
        refraction: 0.0,
        outer_refraction: 0.0,
        pinch: 0.0,
        dispersion: 0.0,
        magnify: 1.0,
        ..glass
    }
}

pub fn regular(dark: bool) -> Material {
    styled(plain(dark), dark)
}

fn plain(dark: bool) -> Material {
    Material {
        blur: 24.0,
        saturation: 1.8,
        refraction: 24.0,
        depth: 20.0,
        shadow: 0.12,
        shadow_radius: 32.0,
        shadow_y: 8.0,
        tint: Some(if dark {
            colors::GLASS_DARK
        } else {
            colors::GLASS_LIGHT
        }),
        ..Material::REGULAR
    }
}

/// `regular` for buttons and the other controls, in the color of the song.
pub fn button(dark: bool) -> Material {
    let glass = plain(dark);
    let tinted = Material {
        tint: glass.tint.map(|tint| crate::song_tone::button(tint, dark)),
        ..glass
    };
    styled(tinted, dark)
}

pub fn raised(dark: bool) -> Material {
    let glass = Material {
        blur: 30.0,
        saturation: 1.8,
        refraction: 28.0,
        depth: 24.0,
        shadow: 0.12,
        shadow_radius: 32.0,
        shadow_y: 8.0,
        // Menus, dialogs, toasts and tooltips take the color of the song.
        tint: Some(crate::song_tone::glass(
            if dark {
                colors::GLASS_DARK
            } else {
                colors::GLASS_LIGHT
            },
            dark,
        )),
        ..Material::THICK
    };
    styled(glass, dark)
}

pub fn control(dark: bool) -> Material {
    let glass = Material {
        blur: 20.0,
        saturation: 1.8,
        tint: Some(crate::song_tone::accent(colors::GLASS_CONTROL)),
        ..Material::CLEAR
    };
    styled(glass, dark)
}

pub fn lens() -> Material {
    moving(Material {
        blur: 24.0,
        saturation: 1.8,
        magnify: 1.08,
        tint: Some(colors::GLASS_LENS),
        ..Material::LENS
    })
}

/// Width of the sidebar; its separator sits right after it.
pub fn sidebar_width() -> f32 {
    if golden() {
        208.0
    } else {
        SIDEBAR_WIDTH
    }
}

/// The width of the classic sidebar.
pub const SIDEBAR_WIDTH: f32 = 240.0;

#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub compact: bool,
    pub sidebar: bool,
    pub content_x: f32,
    pub content_width: f32,
    /// Width used for discrete column counts while a side pane moves.
    pub(crate) grid_width: f32,
    pub player_x: f32,
    pub player_y: f32,
    pub player_width: f32,
    pub player_height: f32,
    /// How much larger than usual the bar is.
    pub player_size: f32,
    pub tab_y: f32,
    pub bottom_inset: f32,
    /// Shelves are rows that slide sideways, not pages.
    pub strips: bool,
    /// Where the page begins.
    pub top: f32,
    /// How far from the lower edge the page ends.
    pub bottom: f32,
}

impl Metrics {
    pub fn new(width: f32, height: f32) -> Self {
        let compact = width < 900.0;
        let sidebar = !compact;
        let content_x = if sidebar {
            sidebar_width() + 28.0
        } else {
            spacing::XL
        };
        let right = spacing::XL;
        let content_width = (width - content_x - right).max(0.0);
        // The bar of macOS 27 is lower and narrower, and floats higher.
        let golden = golden() && !compact;
        let player_height = if compact || golden { 54.0 } else { 72.0 };
        let player_width = if compact {
            (width - 40.0).clamp(0.0, 640.0)
        } else {
            content_width.min(if golden { 700.0 } else { 1040.0 })
        };
        let player_x = if compact {
            (width - player_width) * 0.5
        } else {
            content_x + (content_width - player_width) * 0.5
        };
        let player_y = if compact {
            (height - 137.0).max(80.0)
        } else {
            let gap = if golden { spacing::XL } else { spacing::LG };
            (height - player_height - gap).max(80.0)
        };
        let tab_y = (height - 76.0).max(0.0);
        let bottom_inset = if compact {
            156.0
        } else if golden {
            104.0
        } else {
            120.0
        };
        Self {
            compact,
            sidebar,
            content_x,
            content_width,
            grid_width: content_width,
            player_x,
            player_y,
            player_width,
            player_height,
            player_size: 1.0,
            tab_y,
            bottom_inset,
            strips: compact,
            top: crate::chrome::TITLE_BAR,
            bottom: 0.0,
        }
    }

    /// The screen of a TV: nothing above the page, the sidebar beside it and, with a song, the
    /// bar below it.
    pub fn tv(width: f32, height: f32, song: bool) -> Self {
        let content_x = sidebar_width() + 24.0;
        let content_width = (width - content_x - 24.0).max(0.0);
        let player_height = 72.0;
        let player_y = height - player_height - 12.0;
        Self {
            compact: false,
            sidebar: true,
            content_x,
            content_width,
            grid_width: content_width,
            player_x: content_x,
            player_y,
            player_width: content_width,
            player_height,
            player_size: 1.0,
            tab_y: 0.0,
            bottom_inset: 24.0,
            strips: true,
            top: 14.0,
            bottom: if song { height - player_y + 10.0 } else { 0.0 },
        }
    }

    /// The same with a player bar `size` times as large, that grows upwards and
    /// leaves the pages as much room as before above it.
    pub fn with_player_size(mut self, size: f32) -> Self {
        let size = size.clamp(1.0, 2.0);
        let more = self.player_height * (size - 1.0);
        self.player_size = size;
        self.player_height += more;
        self.player_y = (self.player_y - more).max(80.0);
        self.bottom_inset += more;
        // On a TV the page ends above the bar instead of going on behind it.
        if self.bottom > 0.0 {
            self.bottom += more;
        }
        if !self.compact {
            let width = self.content_width.min(self.player_width * size);
            self.player_x -= (width - self.player_width) * 0.5;
            self.player_width = width;
        }
        self
    }

    pub fn genre_columns(self) -> usize {
        if self.grid_width >= 1080.0 {
            4
        } else if self.grid_width >= 640.0 {
            3
        } else {
            2
        }
    }

    pub fn album_columns(self) -> usize {
        // The covers of a TV, which is seen whole, leave room for a second row.
        if self.strips && !self.compact {
            return 4;
        }
        if self.grid_width >= 1180.0 {
            5
        } else if self.grid_width >= 900.0 {
            4
        } else if self.grid_width >= 560.0 {
            3
        } else {
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Metrics;

    #[test]
    fn compact_layout_stacks_player_above_tabs() {
        let metrics = Metrics::new(390.0, 844.0);
        assert!(metrics.compact);
        assert_eq!(metrics.genre_columns(), 2);
        assert!(metrics.player_y + metrics.player_height <= metrics.tab_y);
        assert_eq!(metrics.player_x, 20.0);
    }

    #[test]
    fn a_larger_player_stays_in_its_place() {
        for (width, height) in [
            (390.0, 844.0),
            (900.0, 700.0),
            (1440.0, 900.0),
            (2560.0, 1440.0),
        ] {
            let usual = Metrics::new(width, height);
            for size in [1.0, 1.25, 1.5] {
                let large = usual.with_player_size(size);
                let bottom = |metrics: &Metrics| metrics.player_y + metrics.player_height;
                assert_eq!(large.player_height, usual.player_height * size);
                assert!((bottom(&large) - bottom(&usual)).abs() < 0.01);
                assert!((height - large.bottom_inset) <= large.player_y);
                assert!(large.player_x + large.player_width <= width);
                if !large.compact {
                    assert!(large.player_x >= large.content_x - 0.01);
                    assert!(large.player_width <= large.content_width);
                }
            }
        }
    }

    #[test]
    fn wide_layout_centers_a_narrower_player() {
        let metrics = Metrics::new(1440.0, 900.0);
        assert!(metrics.sidebar);
        assert!(metrics.player_width <= 1040.0);
        assert!(metrics.player_x >= metrics.content_x);
        assert_eq!(metrics.album_columns(), 4);
    }
}

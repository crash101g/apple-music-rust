//! The lounge mode of the immersive player: a dark room with a violet and an
//! amber glow, haze, and lights out of focus that float. After the nightclub of
//! Homeflix and Nightdeck.

use rust_glass::prelude::*;

use super::rect;

const LIGHTS: usize = 40;
const SPARKS: usize = 28;
/// Gold, amber, pink, lilac, cream and orange.
const COLORS: [u32; 6] = [0xFFCF7A, 0xFFB347, 0xFF6AC1, 0xC38BFF, 0xFFF1C4, 0xFF8F5A];
/// The haze is soft: it needs few pixels.
const HAZE: u32 = 192;

/// A number from `low` to `high`, always the same for the light `index`.
fn pick(index: usize, what: u32, low: f32, high: f32) -> f32 {
    let mut hash =
        (index as u32 + 1).wrapping_mul(0x9E37_79B1) ^ (what + 1).wrapping_mul(0x85EB_CA77);
    hash = (hash ^ (hash >> 15)).wrapping_mul(0x2C1B_3C6D);
    hash = (hash ^ (hash >> 12)).wrapping_mul(0x297A_2D39);
    hash ^= hash >> 15;
    low + (high - low) * (hash as f32 / u32::MAX as f32)
}

/// There and back in twice `seconds`, slower at the ends: from 0 to 1.
fn sway(time: f32, seconds: f32) -> f32 {
    0.5 - 0.5 * (time / seconds * std::f32::consts::PI).cos()
}

/// Clouds in white, whose alpha is how thick they are. The sides meet.
fn clouds() -> Vec<u8> {
    let corner = |x: u32, y: u32, cells: u32| {
        let cell = (y % cells) * cells + x % cells;
        pick(cell as usize, 40 + cells, 0.0, 1.0)
    };
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let mut pixels = Vec::with_capacity((HAZE * HAZE * 4) as usize);
    for y in 0..HAZE {
        for x in 0..HAZE {
            let mut thick = 0.0;
            for (cells, share) in [(3, 0.53), (6, 0.27), (12, 0.13), (24, 0.07)] {
                let at = |v: u32| v as f32 / HAZE as f32 * cells as f32;
                let (left, top) = (at(x).floor(), at(y).floor());
                let (u, v) = (smooth(at(x) - left), smooth(at(y) - top));
                let (left, top) = (left as u32, top as u32);
                let row = |y| corner(left, y, cells) * (1.0 - u) + corner(left + 1, y, cells) * u;
                thick += share * (row(top) * (1.0 - v) + row(top + 1) * v);
            }
            let alpha = ((thick - 0.38) * 2.6).clamp(0.0, 1.0);
            pixels.extend([255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    pixels
}

/// Draws the room over `area` at `time`, in seconds of movement. `shown` goes
/// from 0 to 1. `light` leaves out what the small GPU of a TV has no time for.
pub(super) fn draw(ui: &mut Ui, area: Rect, time: f32, shown: f32, light: bool) {
    let (lights, sparks, hazes) = if light {
        (16, 12, 1)
    } else {
        (LIGHTS, SPARKS, 2)
    };
    let key = crate::glyphs::image_key(("lounge-haze", "", HAZE));
    let haze = match ui.ctx.try_get::<ImageId>(key) {
        Some(haze) => haze,
        None => ui.ctx.add_image(HAZE, HAZE, clouds()),
    };
    ui.ctx.set(key, haze);

    let (width, height) = (area.width(), area.height());
    // As large to the eye in a small window as on a television.
    let unit = (height / 860.0).min(width / 900.0).clamp(0.55, 3.0);
    let at = |x: f32, y: f32| area.min + vec2(width * x, height * y);
    let mut p = ui.painter();
    p.clip = area;
    p.fill(area, Corner::Radius(0.0), Color::hex(0x07040D).alpha(shown));

    // The light from the floor, then the two glows, each with its own sway.
    let floor = Rect::from_center_size(at(0.5, 1.1), vec2(width * 1.1, height * 0.5));
    let violet = Color::hex(0x1F0D38).alpha(0.9 * shown);
    p.shadow(floor, Corner::Capsule, 130.0 * unit, violet);
    for (x, y, color, strength, offset) in [
        (0.16, 0.2, 0x9A35F5, 0.62, 0.0),
        (0.86, 0.84, 0xF0782E, 0.44, 12.0),
    ] {
        let sway = sway(time + offset, 24.0);
        let centre = at(x, y) + vec2(70.0 * sway - 30.0, 20.0 - 55.0 * sway) * unit;
        // One inside the other: the edge has no end to see.
        for (size, soft, share) in [(0.62, 120.0, 0.6), (0.34, 110.0, 0.5)] {
            let size = vec2(width * size, height * size * 1.1) * (0.92 + 0.16 * sway);
            let color = Color::hex(color).alpha(strength * share * shown);
            p.shadow(
                Rect::from_center_size(centre, size),
                Corner::Capsule,
                soft * unit,
                color,
            );
        }
    }

    // Two layers of haze, that cross.
    let haze_layers = [(60.0, 1.0, 0.1, 1.0), (90.0, 0.7, 0.06, -1.0)];
    for (seconds, scale, strength, way) in haze_layers.into_iter().take(hazes) {
        let moved = sway(time, seconds) * way;
        let from = vec2(0.1 - 0.1 * moved, 0.1 + 0.05 * moved);
        let uv = rect(from.x, from.y, 0.75 * scale, 0.75 * scale);
        let tint = Color::hex(0xC9B8FF).alpha(strength * shown);
        p.image(area, Corner::Radius(0.0), haze, uv, tint);
    }

    for index in 0..lights {
        let size = pick(index, 0, 18.0, 140.0);
        let sway = sway(time + pick(index, 1, 0.0, 60.0), pick(index, 2, 14.0, 30.0));
        let centre = at(pick(index, 3, -0.03, 1.03), pick(index, 4, -0.03, 1.03))
            + vec2(70.0 * sway - 30.0, 20.0 - 55.0 * sway) * unit;
        let size = size * (0.92 + 0.16 * sway) * unit;
        let blur = if size > 80.0 * unit {
            pick(index, 5, 14.0, 26.0)
        } else {
            pick(index, 5, 4.0, 10.0)
        };
        let color = Color::hex(COLORS[index % COLORS.len()]);
        let alpha = pick(index, 6, 0.16, 0.6) * shown;
        let disc = |size: f32| Rect::from_center_size(centre, vec2(size, size));
        p.shadow(disc(size), Corner::Capsule, blur * unit, color.alpha(alpha));
        // Only where its edge is too soft to be seen.
        if blur > 12.0 {
            let core = color.lerp(Color::WHITE, 0.3).alpha(alpha * 0.35);
            p.shadow(disc(size * 0.5), Corner::Capsule, blur * unit, core);
        }
    }

    for index in LIGHTS..LIGHTS + sparks {
        let lit = sway(time + pick(index, 1, 0.0, 10.0), pick(index, 2, 1.2, 2.8));
        let centre = at(pick(index, 3, 0.0, 1.0), pick(index, 4, 0.0, 0.7));
        let dot = |size: f32| Rect::from_center_size(centre, vec2(size, size) * unit);
        let size = 1.4 + 2.6 * lit;
        let glow = Color::hex(0xFFD27A).alpha(0.4 * lit * shown);
        p.shadow(dot(size * 3.0), Corner::Capsule, 8.0 * unit, glow);
        p.fill(dot(size), Corner::Capsule, Color::white(0.9 * lit * shown));
    }

    // Darker at the top and behind the bar.
    for (top, from, to) in [(0.0, 0.35, 0.0), (0.7, 0.0, 0.45)] {
        let strip = rect(area.min.x, area.min.y + height * top, width, height * 0.3);
        let (from, to) = (Color::black(from * shown), Color::black(to * shown));
        p.gradient(strip, Corner::Radius(0.0), from, to, vec2(0.0, 1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lights_are_spread_and_keep_their_places() {
        let places: Vec<_> = (0..LIGHTS)
            .map(|index| (pick(index, 3, 0.0, 1.0), pick(index, 4, 0.0, 1.0)))
            .collect();
        for (left, top) in [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5), (0.5, 0.5)] {
            let here = |(x, y): &&(f32, f32)| {
                (left..left + 0.5).contains(x) && (top..top + 0.5).contains(y)
            };
            assert!(places.iter().filter(here).count() >= 5, "at {left}, {top}");
        }
        assert_eq!(pick(7, 3, 0.0, 1.0), pick(7, 3, 0.0, 1.0));
        assert!(sway(0.0, 20.0) < 0.001 && sway(20.0, 20.0) > 0.999);
    }

    #[test]
    fn the_haze_has_holes_and_thick_parts() {
        let pixels = clouds();
        let alphas: Vec<_> = pixels.iter().skip(3).step_by(4).collect();
        assert_eq!(alphas.len(), (HAZE * HAZE) as usize);
        assert!(alphas.iter().any(|a| **a == 0) && alphas.iter().any(|a| **a > 150));
    }
}

//! The controls floating over the artwork use the window's button material.
//! Artist actions share one surface. Transport controls stay on the page.
use super::*;
use rust_glass::widgets::press::PressEffect;

/// The material of a control over the page, and the color to draw on it.
pub(in crate::glass) fn surface(
    ui: &mut Ui,
    id: Id,
    page: Page,
    bounds: Rect,
    press: Option<&PressEffect>,
) -> Color {
    if !bounds.intersects(&ui.clip) {
        return page.ink;
    }
    if crate::theme::solid() {
        let fill = page.paper.lerp(page.ink, 0.12).alpha(1.0);
        ui.painter().fill(bounds, Corner::Capsule, fill);
        return page.ink;
    }
    if ui.surface.is_glass() {
        let fill = ui.surface.fill_color();
        ui.painter().fill(bounds, Corner::Capsule, fill);
        return ui.surface.text_color();
    }
    let mut glass = Glass::new(bounds, Corner::Capsule, ui.ctx.theme.regular);
    let backdrop = ui.ctx.prepare_glass(id.with("material"), &mut glass, true);
    if let Some(press) = press {
        press.apply(&mut glass);
    }
    ui.painter().glass(&glass);
    backdrop.surface().text_color()
}

pub(in crate::glass) fn group(ui: &mut Ui, page: Page, bounds: Rect) -> Color {
    // Match the pixel rounding of the two hit targets at fractional DPI.
    let bounds = bounds.snap(ui.ctx.pixels_per_point);
    surface(ui, ui.id, page, bounds, None)
}

pub(in crate::glass) fn button(
    ui: &mut Ui,
    page: Page,
    icon: Icon,
    name: &str,
    group_ink: Option<Color>,
) -> Response {
    let response = ui.allocate_response(vec2(BUTTON, BUTTON), Sense::Click);
    // A remote has a button of its own to go back with.
    if !(ui.ctx.remote && icon == Icon::ChevronLeft) {
        header_control(ui, &response, Role::Button, name);
    }
    if !response.rect.intersects(&ui.clip) {
        return response;
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        if !ui.ctx.popup_open(response.id.with("ctx")) {
            tooltip(ui.ctx, response.id, response.rect, name);
        }
    }
    let strength = if ui.enabled { 1.0 } else { 0.0 };
    let press = PressEffect::update(ui.ctx, &response, strength);
    let (ink, bounds, highlight) = match group_ink {
        Some(ink) => (
            ink,
            response.rect.shrink(4.0),
            0.08 * press.hover + 0.1 * press.amount,
        ),
        None => (
            surface(ui, response.id, page, press.rect, Some(&press)),
            press.rect,
            0.08 * press.hover,
        ),
    };
    if highlight > 0.0 {
        ui.painter()
            .fill(bounds, Corner::Capsule, ink.alpha(highlight));
    }
    let size = if icon == Icon::Share { 21.0 } else { 22.0 };
    ui.painter()
        .icon(bounds.center(), size * press.scale, icon, ink);
    ui.focus_ring(response.id, bounds, Corner::Capsule);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use am_config::DesignStyle::{Frosted, LiquidGlass, Solid};
    use rust_glass::accessibility::Action;
    use rust_glass::input::{Event, Key};

    #[test]
    fn navigation_keeps_its_hit_targets_and_accessible_actions() {
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        let mut time = 0.;
        for style in [LiquidGlass, Frosted, Solid] {
            crate::theme::set_style(style);
            for dark in [false, true] {
                ctx.theme.dark = dark;
                ctx.theme.regular = crate::theme::regular(dark);
                let page = if dark {
                    Page {
                        ink: Color::WHITE,
                        paper: Color::BLACK,
                    }
                } else {
                    Page {
                        ink: Color::BLACK,
                        paper: Color::WHITE,
                    }
                };
                let scale = if dark { 1.25 } else { 1. };
                let mut frame = |ctx: &mut Context, events: &[Event]| {
                    time += 1. / 60.;
                    let size = vec2(390., 844.);
                    ctx.begin_frame(size, scale, time, events);
                    let id = Id::new("header");
                    let layer = ctx.layer(id, Order::Content);
                    let mut ui = Ui::new(ctx, layer, id, Rect::from_min_size(Vec2::ZERO, size));
                    let back = ui.row_in_rect("back", rect(20., 44., BUTTON, BUTTON), |ui| {
                        button(ui, page, Icon::ChevronLeft, "Back", None)
                    });
                    let group_width = 2. * BUTTON + spacing::SM;
                    let area = rect(size.x - 20. - group_width, 44., group_width, BUTTON);
                    let (share, more) = ui.row_in_rect("actions", area, |ui| {
                        ui.spacing = spacing::SM;
                        let ink = group(ui, page, area);
                        let share = button(ui, page, Icon::Share, "Share", Some(ink));
                        let more = button(ui, page, Icon::Ellipsis, "More", Some(ink));
                        (share, more)
                    });
                    ctx.end_frame();
                    let snapped = area.snap(scale);
                    assert_eq!(share.rect.min, snapped.min);
                    assert_eq!(more.rect.max, snapped.max);
                    [back, share, more]
                };
                let controls = frame(&mut ctx, &[]);
                for (index, name) in ["Back", "Share", "More"].into_iter().enumerate() {
                    let control = &controls[index];
                    assert_eq!(control.rect.size(), vec2(BUTTON, BUTTON));
                    let node = ctx.access_nodes().iter().find(|n| n.label == name).unwrap();
                    assert_eq!(node.rect, control.rect);
                    assert!(node.focusable);
                    let clicks = frame(&mut ctx, &[Event::Access(control.id, Action::Click)]);
                    assert!(clicks[index].clicked());
                    assert_eq!(clicks.iter().filter(|r| r.clicked()).count(), 1);
                }
                let back = controls[0];
                ctx.set_focus(None);
                frame(&mut ctx, &[Event::Key(Key::Tab)]);
                assert!(ctx.shows_focus(back.id));
                assert!(frame(&mut ctx, &[Event::Key(Key::Space)])[0].clicked());
                let at = back.rect.center();
                frame(&mut ctx, &[Event::PointerMoved(at)]);
                let pressed = frame(&mut ctx, &[Event::PointerDown]);
                assert!(pressed[0].held);
                assert_eq!(pressed[0].rect, back.rect);
                assert!(frame(&mut ctx, &[Event::PointerUp])[0].clicked());
                frame(&mut ctx, &[Event::PointerLeft]);
                for _ in 0..180 {
                    if !ctx.wants_repaint() {
                        break;
                    }
                    frame(&mut ctx, &[]);
                }
                assert!(!ctx.wants_repaint());
            }
        }
        crate::theme::set_style(LiquidGlass);
    }
}

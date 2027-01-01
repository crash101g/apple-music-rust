use super::*;
use am_config::DesignStyle::{Frosted, LiquidGlass};
use rust_glass::widgets::segmented::Segmented;

/// A segmented control on a plain background.
struct Choices(usize);

impl rust_glass::App for Choices {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        ctx.theme.dark = true;
        ctx.theme.lens = theme::lens();
        ctx.clear_color = Color::rgb(0.3, 0.1, 0.13);
        let area = Rect::from_min_size(vec2(10.0, 10.0), vec2(300.0, 34.0));
        rust_glass::widgets::panel::region(ctx, "choices", area, |ui| {
            let labels = ["Liquid Glass", "Frosted", "Solid"];
            ui.add(Segmented::new(&mut self.0, &labels).width(300.0));
        });
    }
}

#[test]
#[ignore = "requires a GPU; the glass over a label must not scale it"]
fn selected_label_is_sharp_at_rest() {
    let (w, h) = (640, 108);
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let [liquid, frosted] = [LiquidGlass, Frosted].map(|style| {
            theme::set_style(style);
            let mut host = Headless::new(w, h, scale).unwrap();
            host.settle(&mut Choices(0), 2.0);
            save_preview(&host, w, h, &format!("selected-label-{style:?}-{scale}"));
            host.pixels()
        });
        let pairs = liquid.iter().zip(&frosted);
        let changed = pairs.filter(|(a, b)| a.abs_diff(**b) > 2).count();
        println!("{scale}: {changed} values differ");
        assert_eq!(changed, 0, "at scale {scale}");
    }
}

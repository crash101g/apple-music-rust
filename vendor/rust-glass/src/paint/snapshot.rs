//! A view as it was painted in the frame before, to slide it away or to fade
//! it out while the next one takes its place.

use super::{GShapeInst, IMAGE, LayerList, MaskInst, Paint, PaintMark};
use crate::context::{Context, background_id};
use crate::geometry::{Rect, Vec2, vec2};
use crate::ui::Ui;
use crate::widgets::panel::region_id;

/// What the background and some regions painted in one frame. Nothing in it
/// moves or takes input.
pub struct Snapshot {
    list: LayerList,
    masks: Vec<MaskInst>,
    gshapes: Vec<GShapeInst>,
    ppp: f32,
    /// The glyphs are where they were only in the same atlas.
    atlas: u32,
}

/// Where painted content goes, in points.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// The point that lands on `to`.
    pub from: Vec2,
    /// Where that point goes.
    pub to: Vec2,
    /// The size around that point, 1 to keep it.
    pub scale: f32,
    /// How much of the content is seen, from 0 to 1.
    pub opacity: f32,
    /// What holds the content where it goes, 0 for none. Add the mask with
    /// [`Painter::add_mask`](crate::Painter::add_mask) before the content is
    /// painted.
    pub mask: u32,
}

impl Pose {
    /// Moved by `offset`.
    pub fn moved(offset: Vec2) -> Self {
        Self { from: Vec2::ZERO, to: offset, scale: 1.0, opacity: 1.0, mask: 0 }
    }

    /// Where it is, with this opacity.
    pub fn faded(opacity: f32) -> Self {
        Self { opacity, ..Self::moved(Vec2::ZERO) }
    }
}

/// The lists of the frame before, kept by [`Paint::begin`].
#[derive(Default)]
pub(crate) struct Last {
    layers: Vec<LayerList>,
    masks: Vec<MaskInst>,
    gshapes: Vec<GShapeInst>,
}

impl Snapshot {
    fn new(
        from: &[LayerList],
        layers: &[usize],
        masks: &[MaskInst],
        gshapes: &[GShapeInst],
        (ppp, atlas): (f32, u32),
    ) -> Self {
        let mut list = LayerList::default();
        layers.iter().filter_map(|&layer| from.get(layer)).for_each(|from| list.extend(from));
        Self { list, masks: masks.to_vec(), gshapes: gshapes.to_vec(), ppp, atlas }
    }

    /// The smallest picture under `point`, in points, with sides of `least` or
    /// more.
    pub fn picture_at(&self, point: Vec2, least: f32) -> Option<Rect> {
        let rects = self.list.shapes.iter().filter(|s| s.kind == IMAGE).map(|s| {
            let at = |x: f32, y: f32| vec2(x, y) / self.ppp;
            let seen = Rect { min: at(s.clip[0], s.clip[1]), max: at(s.clip[2], s.clip[3]) };
            (Rect { min: at(s.rect[0], s.rect[1]), max: at(s.rect[2], s.rect[3]) }, seen)
        });
        rects
            .filter(|(r, seen)| r.contains(point) && seen.contains(point))
            .filter(|(r, _)| r.width() >= least && r.height() >= least)
            .map(|(r, _)| r)
            .min_by(|a, b| a.width().total_cmp(&b.width()))
    }
}

impl Paint {
    /// Puts the lists of this frame aside and leaves them empty.
    pub(super) fn keep_last(&mut self) {
        std::mem::swap(&mut self.layers, &mut self.last.layers);
        std::mem::swap(&mut self.data.masks, &mut self.last.masks);
        std::mem::swap(&mut self.data.gshapes, &mut self.last.gshapes);
        while self.layers.len() < self.last.layers.len() {
            self.layers.push(LayerList::default());
        }
    }

    fn last(&self, layers: &[usize], atlas: u32) -> Snapshot {
        let last = &self.last;
        Snapshot::new(&last.layers, layers, &last.masks, &last.gshapes, (self.ppp, atlas))
    }

    fn replay(&mut self, layer: usize, from: &Snapshot) {
        self.ensure_layer(layer);
        let Paint { layers, data, .. } = self;
        let (masks, gshapes) = (data.masks.len() as u32, data.gshapes.len() as u32);
        let here = |mask: u32| if mask == 0 { 0 } else { mask + masks };
        let moved = from.masks.iter().map(|m| MaskInst { parent: here(m.parent), ..*m });
        data.masks.extend(moved);
        data.gshapes.extend_from_slice(&from.gshapes);
        let into = &mut layers[layer];
        let (shapes, glasses) = (into.shapes.len(), into.glasses.len());
        into.extend(&from.list);
        for shape in &mut into.shapes[shapes..] {
            shape.mask = here(shape.mask);
        }
        for (glass, key) in &mut into.glasses[glasses..] {
            glass.mask = here(glass.mask);
            glass.shape_start += gshapes;
            // Not measured: the key belongs to the widget that is still there.
            *key = None;
        }
    }

    /// Moves, scales and fades everything painted into the layer of `mark`
    /// since then, and holds it to the mask of `pose`.
    fn pose_since(&mut self, mark: PaintMark, pose: Pose) {
        let Pose { from, to, scale, opacity, mask } = pose;
        if (scale - 1.0).abs() > 1e-4 || (to - from).length() > 1e-3 {
            self.transform_since(mark, from * self.ppp, to * self.ppp, scale);
        }
        let masks = if mask == 0 { Vec::new() } else { self.masks_since(mark) };
        for m in masks.into_iter().filter(|m| *m > mask) {
            let m = &mut self.data.masks[m as usize - 1];
            if m.parent == 0 {
                m.parent = mask;
            }
        }
        let list = &mut self.layers[mark.layer];
        for &(is_glass, index, _) in &list.order[mark.order.min(list.order.len())..] {
            let own = if is_glass {
                let glass = &mut list.glasses[index as usize].0;
                glass.opacity *= opacity;
                &mut glass.mask
            } else {
                let shape = &mut list.shapes[index as usize];
                shape.color[3] *= opacity;
                shape.color2[3] *= opacity;
                &mut shape.mask
            };
            if *own == 0 {
                *own = mask;
            }
        }
    }
}

impl LayerList {
    fn extend(&mut self, from: &LayerList) {
        let (shapes, glasses) = (self.shapes.len() as u32, self.glasses.len() as u32);
        self.shapes.extend_from_slice(&from.shapes);
        self.glasses.extend_from_slice(&from.glasses);
        let order = from.order.iter().map(|&(is_glass, index, image)| {
            (is_glass, index + if is_glass { glasses } else { shapes }, image)
        });
        self.order.extend(order);
    }
}

impl Context {
    /// What the background and the [regions](crate::widgets::panel::region) of
    /// these names painted in the frame before this one, from the bottom up.
    pub fn last_painted(&self, regions: &[&str]) -> Snapshot {
        let regions = regions.iter().map(|name| region_id(name));
        let layers: Vec<usize> =
            [background_id()].into_iter().chain(regions).filter_map(|id| self.layer_of(id)).collect();
        self.paint.last(&layers, self.text.atlas_age)
    }

    /// Whether the glyphs of `snapshot` are still where it looks for them.
    pub fn can_replay(&self, snapshot: &Snapshot) -> bool {
        snapshot.atlas == self.text.atlas_age && snapshot.ppp == self.pixels_per_point
    }
}

impl Ui<'_> {
    /// Puts this layer behind the others of its order. A click puts it in
    /// front, and a page painted over the whole window would hide them.
    pub fn send_to_back(&mut self) {
        self.ctx.lower_layer(self.layer);
    }

    /// Marks how far this layer is painted now, for [`Self::pose_since`].
    pub fn paint_mark(&mut self) -> PaintMark {
        self.ctx.paint.mark(self.layer)
    }

    /// Moves, scales and fades everything painted into this layer since `mark`.
    /// Input stays where the content was laid out.
    pub fn pose_since(&mut self, mark: PaintMark, pose: Pose) {
        self.ctx.paint.pose_since(mark, pose);
    }

    /// Paints `snapshot` again, where it was. Look at
    /// [`Context::can_replay`] first.
    pub fn replay(&mut self, snapshot: &Snapshot) {
        self.ctx.paint.replay(self.layer, snapshot);
    }

    /// Paints into this layer what the background of this frame has so far.
    pub fn repeat_background(&mut self) {
        let Some(layer) = self.ctx.layer_of(background_id()) else { return };
        let Paint { layers, data, ppp, .. } = &self.ctx.paint;
        let held = (*ppp, self.ctx.text.atlas_age);
        let background = Snapshot::new(layers, &[layer], &data.masks, &data.gshapes, held);
        self.replay(&background);
    }

    /// Paints `content` under everything painted into this layer since `mark`.
    pub fn paint_below(&mut self, mark: PaintMark, content: impl FnOnce(&mut Self)) {
        let above = self.ctx.paint.mark(self.layer).order - mark.order;
        content(self);
        self.ctx.paint.layers[self.layer].order[mark.order..].rotate_left(above);
    }
}

#[cfg(test)]
mod tests {
    use crate::input::Event;
    use crate::prelude::*;
    use crate::widgets::panel::region;

    use super::*;

    const WINDOW: Vec2 = vec2(400.0, 300.0);
    const CARD: Rect = Rect { min: vec2(20.0, 40.0), max: vec2(140.0, 160.0) };

    /// One frame with a picture in a rounded mask, and `more` painted after it.
    fn frame(ctx: &mut Context, time: f64, more: impl FnOnce(&mut Ui)) {
        ctx.begin_frame(WINDOW, 2.0, time, &[]);
        region(ctx, "page", Rect { min: Vec2::ZERO, max: WINDOW }, |ui| {
            let mask = ui.painter().add_mask(CARD, 8.0, false, Default::default());
            let uv = rect(0.0, 0.0, 1.0, 1.0);
            ui.painter().with_mask(mask, |p| p.image(CARD, 0.0, ImageId(3), uv, Color::WHITE));
            more(ui);
        });
        ctx.end_frame();
    }

    #[test]
    fn a_page_is_painted_again_after_it_is_gone() {
        let mut ctx = Context::new();
        frame(&mut ctx, 0.0, |_| {});
        ctx.begin_frame(WINDOW, 2.0, 0.1, &[]);
        let page = ctx.last_painted(&["page", "unknown"]);
        assert_eq!(page.picture_at(vec2(60.0, 60.0), 100.0), Some(CARD));
        assert_eq!(page.picture_at(vec2(60.0, 60.0), 130.0), None, "too small");
        assert_eq!(page.picture_at(vec2(200.0, 60.0), 100.0), None);
        region(&mut ctx, "page", Rect { min: Vec2::ZERO, max: WINDOW }, |ui| {
            let all = ui.max_rect;
            let window = ui.painter().add_mask(all, 0.0, false, Default::default());
            ui.painter().fill(CARD, 0.0, Color::WHITE);
            let mark = ui.paint_mark();
            assert!(ui.ctx.can_replay(&page));
            ui.replay(&page);
            let pose = Pose { opacity: 0.5, mask: window, ..Pose::moved(vec2(100.0, 0.0)) };
            ui.pose_since(mark, pose);
        });
        ctx.end_frame();
        let data = &ctx.paint.data;
        assert_eq!(data.shapes[0].rect, [40.0, 80.0, 280.0, 320.0], "the new page stays");
        let (shape, mask) = (data.shapes[1], data.masks[1]);
        assert_eq!(shape.rect, [240.0, 80.0, 480.0, 320.0]);
        assert_eq!((shape.color[3], shape.mask), (0.5, 2));
        assert_eq!((mask.rect, mask.parent), (shape.rect, 1));
    }

    #[test]
    fn a_page_is_painted_over_a_copy_of_the_background() {
        let mut ctx = Context::new();
        ctx.begin_frame(WINDOW, 1.0, 0.0, &[]);
        ctx.background().fill(rect(0.0, 0.0, 9.0, 9.0), 0.0, Color::WHITE);
        region(&mut ctx, "page", Rect { min: Vec2::ZERO, max: WINDOW }, |ui| {
            ui.painter().fill(rect(0.0, 0.0, 1.0, 1.0), 0.0, Color::WHITE);
            let mark = ui.paint_mark();
            ui.painter().fill(rect(0.0, 0.0, 2.0, 2.0), 0.0, Color::WHITE);
            ui.paint_below(mark, |ui| ui.repeat_background());
            ui.pose_since(mark, Pose::moved(vec2(5.0, 0.0)));
        });
        ctx.end_frame();
        let painted: Vec<_> = ctx.paint.data.shapes.iter().map(|s| (s.rect[0], s.rect[2])).collect();
        assert_eq!(painted, [(0.0, 9.0), (0.0, 1.0), (5.0, 14.0), (5.0, 7.0)]);
    }

    #[test]
    fn a_page_that_was_clicked_goes_back_under_the_rest() {
        let mut ctx = Context::new();
        let window = Rect { min: Vec2::ZERO, max: WINDOW };
        let mut front = |events: &[Event], back: bool| {
            ctx.begin_frame(WINDOW, 1.0, 0.0, events);
            region(&mut ctx, "page", window, |ui| {
                let id = ui.make_id("card");
                ui.interact(id, CARD, Sense::Click);
                ui.painter().fill(window, 0.0, Color::WHITE);
                if back {
                    ui.send_to_back();
                }
            });
            region(&mut ctx, "bar", window, |ui| ui.painter().fill(CARD, 0.0, Color::WHITE));
            ctx.end_frame();
            ctx.paint.data.shapes[1].rect
        };
        let (page, bar) = ([0.0, 0.0, 400.0, 300.0], [20.0, 40.0, 140.0, 160.0]);
        assert_eq!(front(&[], false), bar);
        front(&[Event::PointerMoved(CARD.center())], false);
        assert_eq!(front(&[Event::PointerDown], false), page, "a click raises it");
        assert_eq!(front(&[Event::PointerUp], true), bar);
    }

    #[test]
    fn a_page_from_another_atlas_is_not_painted() {
        let mut ctx = Context::new();
        frame(&mut ctx, 0.0, |_| {});
        ctx.begin_frame(WINDOW, 2.0, 0.1, &[]);
        let page = ctx.last_painted(&["page"]);
        ctx.end_frame();
        ctx.text.atlas_age += 1;
        assert!(!ctx.can_replay(&page));
    }
}

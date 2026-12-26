use super::*;
use tiny_skia::{Paint, PathBuilder, Transform};

impl App {
    pub(super) fn picker(&mut self, f: &mut Frame, x: f32, y: f32, limit: f32) {
        let label = self.router.manual.as_deref().map(short).unwrap_or("Auto");
        let text_width = f.measure(label, BODY).min(limit - 36.);
        let a = Area(x, y - 17., text_width + 36., 34.);
        let action = Action::Control(PICK);
        self.input.register(a, action);
        if self.input.highlight(action).is_some() || self.input.focus == action {
            f.rect(
                a,
                17.,
                SURFACE_HOVER,
                (self.input.focus == action).then(|| f.theme.focus()),
            );
        }
        f.label(label, x + 10., y, BODY, text_width + 1., INK);
        let mut path = PathBuilder::new();
        let cx = x + text_width + 22.;
        path.move_to(cx - 4., y - 2.);
        path.line_to(cx, y + 2.);
        path.line_to(cx + 4., y - 2.);
        let mut paint = Paint::default();
        paint.set_color(f.theme.color(DIM));
        let scale = f.pixels.width() as f32 / self.window_width;
        f.pixels.stroke_path(
            &path.finish().unwrap(),
            &paint,
            &tiny_skia::Stroke {
                width: 1.55,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Default::default()
            },
            Transform::from_scale(scale, scale),
            None,
        );
    }

    pub(super) fn reply_copy(input: &mut Input, f: &mut Frame, x: f32, y: f32, index: usize) {
        let action = Action::Control(COPY + index);
        let area = Area(x - 14., y - 14., 28., 28.);
        input.register(area, action);
        if input.highlight(action).is_some() || input.focus == action {
            f.rect(
                area,
                R_MD,
                SURFACE_HOVER,
                (input.focus == action).then(|| f.theme.focus()),
            );
        }
        for (dx, dy) in [(-6., -7.), (-3., -4.)] {
            f.rect(
                Area(x + dx, y + dy, 10., 11.),
                2.5,
                GLASS,
                Some(DIM.lerp(INK, 0.32)),
            );
        }
    }

    pub(super) fn meter(&self, f: &mut Frame, x: f32, cy: f32, width: f32) {
        let n = ((width / 6.) as usize).min(self.levels.len());
        let left = x + (width - n as f32 * 6.) * 0.5;
        for (i, &sample) in self.levels.iter().rev().take(n).rev().enumerate() {
            let amount = if f.theme.reduced { 0. } else { sample };
            let height = 3. + amount * 27.;
            f.rect(
                Area(left + i as f32 * 6., cy - height / 2., 3., height),
                1.5,
                ON.lerp(DIM, 0.28)
                    .scale_alpha(0.35 + 0.65 * i as f32 / n as f32),
                None,
            );
        }
    }

    pub(super) fn glyph(&mut self, f: &mut Frame, id: usize, x: f32, y: f32, solid: bool) {
        let action = Action::Control(id);
        let a = Area(x - 20., y - 20., 40., 40.);
        self.input.register(a, action);
        let hover = self.input.highlight(action);
        let ink = if solid { FILL } else { WINDOW_INK };
        if solid || hover.is_some() || self.input.focus == action {
            let fill = if solid {
                f.theme
                    .focus()
                    .scale_alpha(if hover.is_some() { 0.83 } else { 1. })
            } else if hover.is_some() {
                SURFACE_PRESSED
            } else {
                SURFACE_HOVER
            };
            f.rect(
                a,
                20.,
                fill,
                (self.input.focus == action).then(|| f.theme.focus()),
            );
        }
        let mut line = |dx: f32, dy: f32, w: f32, h: f32| {
            f.rect(
                Area(x + dx - w / 2., y + dy - h / 2., w, h),
                w.min(h) / 2.,
                ink,
                None,
            )
        };
        match id {
            MORE => {
                line(0., 0., 18., 2.);
                line(0., 0., 2., 18.)
            }
            STOP => f.rect(Area(x - 6., y - 6., 12., 12.), 3., ink, None),
            DICTATE if !self.listening() => {
                for (i, h) in [7., 14., 21., 12., 6.].into_iter().enumerate() {
                    line((i as f32 - 2.) * 4., 0., 2.4, h);
                }
            }
            _ => {
                let mut path = PathBuilder::new();
                if id == DICTATE || id == INSERT {
                    path.move_to(x - 8., y);
                    path.line_to(x - 2., y + 6.);
                    path.line_to(x + 8., y - 6.);
                } else {
                    path.move_to(x, y + 8.);
                    path.line_to(x, y - 8.);
                    path.move_to(x - 7., y - 1.);
                    path.line_to(x, y - 8.);
                    path.line_to(x + 7., y - 1.);
                }
                let mut p = Paint::default();
                p.set_color(f.theme.color(ink));
                let sc = f.pixels.width() as f32 / self.window_width;
                f.pixels.stroke_path(
                    &path.finish().unwrap(),
                    &p,
                    &tiny_skia::Stroke {
                        width: 2.2,
                        line_cap: tiny_skia::LineCap::Round,
                        line_join: tiny_skia::LineJoin::Round,
                        ..Default::default()
                    },
                    Transform::from_scale(sc, sc),
                    None,
                )
            }
        }
    }
}

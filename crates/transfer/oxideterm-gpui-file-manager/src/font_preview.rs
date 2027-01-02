use gpui::{canvas, div, point, prelude::*, px, rgb};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use swash::{
    FontRef,
    scale::ScaleContext,
    shape::ShapeContext,
    zeno::{Command, PathData},
};

/// A preview face must never enter the application's shared font database.
pub struct FontSpecimen {
    pub family: String,
    bytes: Vec<u8>,
    samples: RefCell<HashMap<(String, u32, u32), Rc<Vec<Vec<Glyph>>>>>,
}
struct Glyph {
    width: f32,
    path: Option<gpui::Path>,
    fallback: Option<String>,
}

impl FontSpecimen {
    pub fn new(bytes: Vec<u8>, fallback: String) -> Option<Rc<Self>> {
        let bytes = oxideterm_preview::normalize_preview_font_bytes(bytes)?;
        let font = FontRef::from_index(&bytes, 0)?;
        if !ScaleContext::new().builder(font).build().has_outlines() {
            return None;
        }
        let family = oxideterm_preview::font_family_name_from_bytes(&bytes).unwrap_or(fallback);
        Some(Rc::new(Self {
            family,
            bytes,
            samples: RefCell::default(),
        }))
    }
    pub fn render(&self, text: &str, size: f32, height: f32, color: u32) -> gpui::Div {
        let mut cache = self.samples.borrow_mut();
        let key = (text.to_owned(), size.to_bits(), height.to_bits());
        if cache.len() >= 16 && !cache.contains_key(&key) {
            cache.clear();
        }
        let rows = cache
            .entry(key)
            .or_insert_with(|| self.shape(text, size, height))
            .clone();
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .text_size(px(size))
            .line_height(px(height))
            .text_color(rgb(color));
        for row in rows.iter() {
            let mut line = div().w_full().min_h(px(height)).flex().flex_wrap();
            for glyph in row {
                if let Some(fallback) = &glyph.fallback {
                    line = line.child(div().child(fallback.clone()));
                } else {
                    let path = glyph.path.clone();
                    line = line.child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                if let Some(p) = path {
                                    window.paint_path(p.translated(bounds.origin), rgb(color));
                                }
                            },
                        )
                        .flex_none()
                        .w(px(glyph.width))
                        .h(px(height)),
                    );
                }
            }
            body = body.child(line);
        }
        body
    }
    fn shape(&self, text: &str, size: f32, height: f32) -> Rc<Vec<Vec<Glyph>>> {
        let font = FontRef::from_index(&self.bytes, 0).expect("validated preview font");
        let metrics = font.metrics(&[]).scale(size);
        let baseline = if metrics.ascent > 0.0 && (metrics.ascent + metrics.descent) > 0.0 {
            let line_box = metrics.ascent + metrics.descent;
            ((height - line_box) * 0.5 + metrics.ascent).clamp(size * 0.6, height * 0.92)
        } else {
            (height - size) * 0.5 + size * 0.82
        };
        let mut shaping = ShapeContext::new();
        let mut scales = ScaleContext::new();
        let mut scaler = scales.builder(font).size(size).build();
        let mut rows = Vec::new();
        for line in text.split('\n') {
            let mut row = Vec::new();
            let mut shaper = shaping.builder(font).size(size).build();
            shaper.add_str(line);
            shaper.shape_with(|cluster| {
                if cluster.glyphs.iter().any(|g| g.id == 0) {
                    let part = &line[cluster.source.start as usize..cluster.source.end as usize];
                    row.push(Glyph {
                        width: 0.,
                        path: None,
                        fallback: Some(part.to_owned()),
                    });
                    return;
                }
                for glyph in cluster.glyphs {
                    let path = scaler.scale_outline(glyph.id).and_then(|outline| {
                        let mut path = gpui::PathBuilder::fill();
                        let at = |p: swash::zeno::Point| {
                            point(px(glyph.x + p.x), px(baseline - glyph.y - p.y))
                        };
                        for cmd in outline.path().commands() {
                            match cmd {
                                Command::MoveTo(p) => path.move_to(at(p)),
                                Command::LineTo(p) => path.line_to(at(p)),
                                Command::QuadTo(c, p) => path.curve_to(at(p), at(c)),
                                Command::CurveTo(a, b, p) => {
                                    path.cubic_bezier_to(at(p), at(a), at(b))
                                }
                                Command::Close => path.close(),
                            }
                        }
                        path.build().ok()
                    });
                    row.push(Glyph {
                        width: glyph.advance.max(0.),
                        path,
                        fallback: None,
                    });
                }
            });
            rows.push(row);
        }
        Rc::new(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::FontSpecimen;

    #[test]
    fn font_specimen_loads_and_shapes_bundled_ttf_and_rejects_invalid_bytes() {
        let ttf = include_bytes!("../../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf");
        let specimen = FontSpecimen::new(ttf.to_vec(), "fallback".into())
            .expect("bundled TTF should load into FontSpecimen");
        assert!(
            specimen.family.contains("IBM Plex Sans"),
            "unexpected font family: {}",
            specimen.family
        );
        let rows = specimen.shape("Abc 123", 24.0, 32.0);
        assert_eq!(rows.len(), 1);
        assert!(
            rows[0]
                .iter()
                .any(|glyph| glyph.path.is_some() && glyph.width > 0.0),
            "expected shaped vector glyph outlines"
        );
        assert!(FontSpecimen::new(b"not a font".to_vec(), "fallback".into()).is_none());
    }
}

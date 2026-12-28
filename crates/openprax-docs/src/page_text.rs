//! What stands on a PDF page and where, for tests of the printed text.

use hayro::hayro_interpret::font::Glyph;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache, Paint,
    PathDrawMode, SoftMask, TransformExt, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::kurbo::{Affine, BezPath, Point, Rect, Shape};

use crate::preview::interpreter_settings;

/// One character; the position is its start on the base line, in points from
/// the top left corner.
#[derive(Debug, Clone)]
pub(crate) struct Letter {
    pub text: String,
    pub at: Point,
    /// Font size in points.
    pub size: f64,
}

#[derive(Debug, Default)]
pub(crate) struct PageText {
    pub width: f64,
    pub height: f64,
    pub letters: Vec<Letter>,
    /// Lines and other shapes.
    pub shapes: Vec<Rect>,
}

impl PageText {
    /// The text line by line from top to bottom, words separated by one space.
    pub fn text(&self) -> String {
        let mut letters: Vec<&Letter> = self.letters.iter().collect();
        letters.sort_by(|a, b| a.at.y.total_cmp(&b.at.y).then(a.at.x.total_cmp(&b.at.x)));
        let mut lines: Vec<(f64, Vec<&Letter>)> = Vec::new();
        for l in letters {
            match lines.last_mut() {
                Some((y, line)) if l.at.y - *y < 1.0 => line.push(l),
                _ => lines.push((l.at.y, vec![l])),
            }
        }
        lines
            .into_iter()
            .map(|(_, mut line)| {
                line.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
                let mut out = String::new();
                let mut last: Option<&Letter> = None;
                for l in line {
                    // Wider than any letter: another column.
                    if last.is_some_and(|p| l.at.x - p.at.x > 1.5 * p.size) {
                        out.push(' ');
                    }
                    out.push_str(&l.text);
                    last = Some(l);
                }
                out.split_whitespace().collect::<Vec<_>>().join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The text without line breaks, to look for something that may wrap.
    pub fn flat(&self) -> String {
        self.text().replace('\n', " ")
    }
}

struct Collector(PageText);

impl<'a> Device<'a> for Collector {
    fn set_soft_mask(&mut self, _: Option<SoftMask<'a>>) {}
    fn set_blend_mode(&mut self, _: BlendMode) {}
    fn draw_path(&mut self, path: &BezPath, at: Affine, _: &Paint<'a>, _: &PathDrawMode) {
        self.0.shapes.push((at * path.clone()).bounding_box());
    }
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph(
        &mut self,
        glyph: &Glyph<'a>,
        transform: Affine,
        glyph_transform: Affine,
        _: &Paint<'a>,
        _: &GlyphDrawMode,
    ) {
        let text = match glyph.as_unicode() {
            Some(BfString::Char(c)) => c.to_string(),
            Some(BfString::String(s)) => s,
            None => "\u{FFFD}".to_owned(),
        };
        let at = transform * glyph_transform;
        self.0.letters.push(Letter {
            text,
            at: at * Point::ORIGIN,
            // Glyphs are drawn in thousandths of the font size.
            size: at.determinant().abs().sqrt() * 1000.0,
        });
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: Affine) {}
    fn pop_clip_path(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

pub(crate) fn pages(pdf: &[u8]) -> Vec<PageText> {
    let pdf = Pdf::new(pdf.to_vec()).unwrap();
    let cache = InterpreterCache::new();
    pdf.pages()
        .iter()
        .map(|page| {
            let (width, height) = page.render_dimensions();
            let (width, height) = (f64::from(width), f64::from(height));
            let mut context = Context::new(
                page.initial_transform(true).to_kurbo(),
                Rect::new(0.0, 0.0, width, height),
                &cache,
                page.xref(),
                interpreter_settings(),
            );
            let mut device = Collector(PageText {
                width,
                height,
                ..PageText::default()
            });
            interpret_page(page, &mut context, &mut device);
            device.0
        })
        .collect()
}

//! Text of a PDF file, line by line with its place on the page (P3-21): for
//! reports of other programs that a practice brings along.

use hayro::hayro_interpret::font::Glyph;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache, Paint,
    PathDrawMode, SoftMask, TransformExt, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::kurbo::{Affine, BezPath, Point, Rect};

use crate::preview::{PreviewError, interpreter_settings};

/// More text than any record on paper; a damaged file must not fill the memory.
const MAX_GLYPHS: usize = 5_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    /// From 0.
    pub page: usize,
    /// From the left and upper edge of the page, in points.
    pub left: f64,
    pub top: f64,
    /// `None` if the file does not contain the font.
    pub bold: Option<bool>,
    pub text: String,
}

/// All lines of a PDF from top to bottom. Text beside other text at the same
/// height is a line of its own if there is a wide gap or bold type on one side
/// of a gap only.
pub fn pdf_lines(data: &[u8]) -> Result<Vec<TextLine>, PreviewError> {
    // The file comes from outside; a panic of the library over a damaged one
    // must not end the program.
    std::panic::catch_unwind(|| read(data)).unwrap_or(Err(PreviewError::Unreadable))
}

fn read(data: &[u8]) -> Result<Vec<TextLine>, PreviewError> {
    let pdf = Pdf::new(data.to_vec()).map_err(|_| PreviewError::Unreadable)?;
    let cache = InterpreterCache::new();
    let mut settings = interpreter_settings();
    settings.render_annotations = false;
    let mut lines = Vec::new();
    let mut left = MAX_GLYPHS;
    for (number, page) in pdf.pages().iter().enumerate() {
        let (width, height) = page.render_dimensions();
        let area = Rect::new(0.0, 0.0, width.into(), height.into());
        let upright = page.initial_transform(true).to_kurbo();
        let mut context = Context::new(upright, area, &cache, page.xref(), settings.clone());
        let mut glyphs = Glyphs {
            found: Vec::new(),
            left,
        };
        interpret_page(page, &mut context, &mut glyphs);
        left = glyphs.left;
        lines.extend(arrange(number, glyphs.found));
    }
    Ok(lines)
}

struct Placed {
    at: Point,
    /// Where the next one would follow.
    end: f64,
    size: f64,
    bold: Option<bool>,
    text: String,
}

struct Glyphs {
    found: Vec<Placed>,
    left: usize,
}

/// Groups what was drawn at one height, and splits it at wide gaps.
fn arrange(page: usize, mut glyphs: Vec<Placed>) -> Vec<TextLine> {
    glyphs.sort_by(|a, b| a.at.y.total_cmp(&b.at.y));
    let mut rows: Vec<Vec<Placed>> = Vec::new();
    for g in glyphs {
        match rows.last_mut() {
            Some(row) if (g.at.y - row[0].at.y).abs() < 0.35 * g.size.max(row[0].size) => {
                row.push(g);
            }
            _ => rows.push(vec![g]),
        }
    }
    let mut lines = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        let mut line: Option<TextLine> = None;
        let mut end = f64::MIN;
        for g in row {
            let gap = g.at.x - end;
            let other_type = line.as_ref().is_some_and(|l| l.bold != g.bold);
            if gap > 2.5 * g.size || (other_type && gap > 0.2 * g.size) {
                lines.extend(line.take());
            }
            let line = line.get_or_insert_with(|| TextLine {
                page,
                left: g.at.x,
                top: g.at.y - g.size,
                bold: g.bold,
                text: String::new(),
            });
            if gap > 0.2 * g.size && !line.text.is_empty() && !line.text.ends_with(' ') {
                line.text.push(' ');
            }
            line.text.push_str(&g.text);
            end = end.max(g.end);
        }
        lines.extend(line);
    }
    for line in &mut lines {
        line.text = line.text.trim().to_owned();
    }
    lines.retain(|l| !l.text.is_empty());
    lines
}

fn is_bold(glyph: &Glyph<'_>) -> Option<bool> {
    let Glyph::Outline(glyph) = glyph else {
        return None;
    };
    let font = glyph.font_data()?;
    let named = font
        .postscript_name
        .is_some_and(|n| n.to_lowercase().contains("bold"));
    Some(named || font.weight.is_some_and(|w| w >= 600))
}

impl<'a> Device<'a> for Glyphs {
    fn draw_glyph(
        &mut self,
        glyph: &Glyph<'a>,
        transform: Affine,
        glyph_transform: Affine,
        _: &Paint<'a>,
        _: &GlyphDrawMode,
    ) {
        if self.left == 0 {
            return;
        }
        let text = match glyph.as_unicode() {
            Some(BfString::Char(c)) => c.to_string(),
            Some(BfString::String(s)) => s,
            // Something is there that has no letters: say so.
            None => "\u{fffd}".to_owned(),
        };
        if text.chars().any(char::is_control) {
            return;
        }
        // Glyphs are drawn 1000 units high.
        let place = transform * glyph_transform;
        let at = place * Point::ZERO;
        let size = (place * Point::new(0.0, 1000.0) - at).hypot();
        let width = match glyph {
            Glyph::Outline(g) => f64::from(g.advance_width().unwrap_or(500.0)),
            Glyph::Type3(_) => 500.0,
        };
        let end = (place * Point::new(width, 0.0)).x;
        if !(at.x.is_finite() && at.y.is_finite() && size.is_finite() && size > 0.0) {
            return;
        }
        self.left -= 1;
        self.found.push(Placed {
            at,
            end,
            size,
            bold: is_bold(glyph),
            text,
        });
    }

    fn set_soft_mask(&mut self, _: Option<SoftMask<'a>>) {}
    fn set_blend_mode(&mut self, _: BlendMode) {}
    fn draw_path(&mut self, _: &BezPath, _: Affine, _: &Paint<'a>, _: &PathDrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: Affine) {}
    fn pop_clip_path(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by `make.py` in `openprax-app`; everybody in it is invented.
    const FILE: &[u8] = include_bytes!("../../openprax-app/tests/fixtures/soliprax/auskunft.pdf");

    #[test]
    fn lines_come_in_order_with_their_place() {
        let lines = pdf_lines(FILE).unwrap();
        let first = &lines[0];
        assert_eq!(
            first.text,
            "Auskunft über gespeicherte Daten (gemäß Artikel 15 DSGVO)"
        );
        assert!((first.left - 71.0).abs() < 1.0 && (first.top - 45.0).abs() < 1.0);
        assert_eq!((first.page, first.bold), (0, None));

        // A label and its value are two lines at one height.
        let at = |text: &str| lines.iter().position(|l| l.text == text).unwrap();
        let (label, value) = (at("Geburtsdatum:"), at("07.03.1961"));
        assert_eq!(value.abs_diff(label), 1);
        assert!(lines[value].left > 170.0);
        assert!(at("Dauerdiagnose") > at("Medikation"));
        assert_eq!(lines[at("Medikation")].page, 1);
        assert!(lines.iter().any(|l| l.text == "Eisen 1–0–0"));
    }

    /// Our own documents contain their fonts.
    #[test]
    fn bold_type_is_recognised() {
        let doc = crate::invoice::invoice_pdf(&crate::invoice::tests::sample()).unwrap();
        let lines = pdf_lines(&doc).unwrap();
        assert!(lines.iter().any(|l| l.bold == Some(true)));
        assert!(lines.iter().any(|l| l.bold == Some(false)));
        assert!(lines.iter().all(|l| !l.text.contains('\u{fffd}')));
    }

    #[test]
    fn damaged_files_are_refused() {
        assert_eq!(pdf_lines(b"%PDF-1.7"), Err(PreviewError::Unreadable));
        for end in (0..FILE.len()).step_by(41) {
            let _ = pdf_lines(&FILE[..end]);
        }
    }
}

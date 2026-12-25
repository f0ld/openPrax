//! Page previews of PDF attachments (P3-06).
//!
//! Rendering uses `hayro`, the pure-Rust rasteriser Typst already depends on,
//! with Typst's bundled replacements for the 14 PDF standard fonts. No native
//! library is involved.

use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::font::{FontData, FontQuery, StandardFont};
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{RenderCache, RenderSettings};

/// Why a PDF cannot be previewed.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PreviewError {
    #[error("Die PDF-Datei ist beschädigt oder verschlüsselt.")]
    Unreadable,
    #[error("Die PDF-Datei hat keine Seite {0}.")]
    NoSuchPage(usize),
}

/// One rendered page: straight RGBA, 4 bytes per pixel, row by row.
#[derive(Debug)]
pub struct PageImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Pages in the document.
    pub page_count: usize,
}

/// Renders page `index` (0-based) so that its longer side is at most
/// `max_side` pixels, on a white background.
pub fn render_pdf_page(
    data: &[u8],
    index: usize,
    max_side: u32,
) -> Result<PageImage, PreviewError> {
    let pdf = Pdf::new(data.to_vec()).map_err(|_| PreviewError::Unreadable)?;
    let pages = pdf.pages();
    let page = pages
        .get(index)
        .ok_or(PreviewError::NoSuchPage(index + 1))?;
    let (w, h) = page.render_dimensions();
    if !(w > 0.0 && h > 0.0) {
        return Err(PreviewError::Unreadable);
    }
    #[allow(clippy::cast_precision_loss)] // pixel sizes are small
    let scale = max_side as f32 / w.max(h);
    let settings = RenderSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
        ..RenderSettings::default()
    };
    let pixmap = hayro::render(
        page,
        &RenderCache::new(),
        &interpreter_settings(),
        &settings,
    );
    // The background is opaque white, so premultiplied equals straight alpha.
    Ok(PageImage {
        width: u32::from(pixmap.width()),
        height: u32::from(pixmap.height()),
        rgba: pixmap.data_as_u8_slice().to_vec(),
        page_count: pages.len(),
    })
}

pub(crate) fn interpreter_settings() -> InterpreterSettings {
    InterpreterSettings {
        font_resolver: Arc::new(|query| match query {
            FontQuery::Standard(s) => standard_font(*s),
            FontQuery::Fallback(f) => standard_font(f.pick_standard_font()),
        }),
        cmap_resolver: Arc::new(|_| None),
        warning_sink: Arc::new(|_| {}),
        render_annotations: true,
    }
}

/// Typst's metric-compatible replacements for the PDF standard fonts.
#[allow(clippy::unnecessary_wraps)] // the resolver's signature
fn standard_font(font: StandardFont) -> Option<(FontData, u32)> {
    use typst_assets::pdf as f;
    let bytes: &'static [u8] = match font {
        StandardFont::Helvetica => f::SANS,
        StandardFont::HelveticaBold => f::SANS_BOLD,
        StandardFont::HelveticaOblique => f::SANS_ITALIC,
        StandardFont::HelveticaBoldOblique => f::SANS_BOLD_ITALIC,
        StandardFont::Courier => f::FIXED,
        StandardFont::CourierBold => f::FIXED_BOLD,
        StandardFont::CourierOblique => f::FIXED_ITALIC,
        StandardFont::CourierBoldOblique => f::FIXED_BOLD_ITALIC,
        StandardFont::TimesRoman => f::SERIF,
        StandardFont::TimesBold => f::SERIF_BOLD,
        StandardFont::TimesItalic => f::SERIF_ITALIC,
        StandardFont::TimesBoldItalic => f::SERIF_BOLD_ITALIC,
        StandardFont::ZapfDingBats => f::DING_BATS,
        StandardFont::Symbol => f::SYMBOL,
    };
    Some((Arc::new(bytes), 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page A4 PDF with a black square, written by hand.
    fn tiny_pdf() -> Vec<u8> {
        let content = b"0 0 0 rg 100 100 200 200 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                String::from_utf8_lossy(content)
            ),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn renders_first_page_within_bounds() {
        let img = render_pdf_page(&tiny_pdf(), 0, 800).unwrap();
        assert_eq!(img.page_count, 1);
        assert_eq!(img.height, 800);
        assert!(img.width < 800 && img.width > 500);
        assert_eq!(img.rgba.len(), (img.width * img.height * 4) as usize);
        // Top-left is white background; the square near the bottom-left is black.
        assert_eq!(&img.rgba[..4], &[255, 255, 255, 255]);
        let (x, y) = (img.width / 4, img.height * 3 / 4);
        let i = ((y * img.width + x) * 4) as usize;
        assert_eq!(&img.rgba[i..i + 3], &[0, 0, 0]);
    }

    #[test]
    fn rejects_garbage_and_missing_pages() {
        assert_eq!(
            render_pdf_page(b"kein pdf", 0, 100).unwrap_err(),
            PreviewError::Unreadable
        );
        assert_eq!(
            render_pdf_page(&tiny_pdf(), 3, 100).unwrap_err(),
            PreviewError::NoSuchPage(4)
        );
    }
}

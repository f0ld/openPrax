//! A minimal Typst world: one template, one JSON data file, bundled fonts.

use std::sync::LazyLock;

use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;

#[derive(Debug, thiserror::Error)]
pub enum DocError {
    #[error("PDF-Vorlage fehlerhaft: {0}")]
    Template(String),
    #[error("PDF-Daten: {0}")]
    Data(#[from] serde_json::Error),
    #[error(
        "Die Angaben zu Praxis und Person sind zu lang für dieses Papier. \
         Bitte ein größeres wählen."
    )]
    NoRoom,
}

struct Fonts {
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

/// The fonts the templates use (see `fonts/README.md`).
const FONT_FILES: [&[u8]; 6] = [
    include_bytes!("../fonts/LibertinusSerif-Regular.otf"),
    include_bytes!("../fonts/LibertinusSerif-Bold.otf"),
    include_bytes!("../fonts/LibertinusSerif-Italic.otf"),
    include_bytes!("../fonts/LibertinusSerif-BoldItalic.otf"),
    include_bytes!("../fonts/DejaVuSansMono.ttf"),
    include_bytes!("../fonts/DejaVuSansMono-Bold.ttf"),
];

static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let fonts: Vec<Font> = FONT_FILES
        .into_iter()
        .flat_map(|data| Font::iter(Bytes::new(data)))
        .collect();
    Fonts {
        book: LazyHash::new(FontBook::from_fonts(&fonts)),
        fonts,
    }
});

static LIBRARY: LazyLock<LazyHash<Library>> = LazyLock::new(|| LazyHash::new(Library::default()));

fn file_id(path: &str) -> FileId {
    RootedPath::new(
        VirtualRoot::Project,
        VirtualPath::new(path).expect("valid virtual path"),
    )
    .intern()
}

/// Path the templates read their data from.
const DATA_PATH: &str = "/data.json";

struct DocWorld {
    main: Source,
    data_id: FileId,
    data: Bytes,
    today: jiff::civil::Date,
}

impl World for DocWorld {
    fn library(&self) -> &LazyHash<Library> {
        &LIBRARY
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &FONTS.book
    }

    fn main(&self) -> FileId {
        self.main.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            Ok(self.main.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.data_id {
            Ok(self.data.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }

    fn font(&self, index: usize) -> Option<Font> {
        FONTS.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<typst::foundations::Duration>) -> Option<Datetime> {
        Datetime::from_ymd(
            self.today.year().into(),
            self.today.month().try_into().ok()?,
            self.today.day().try_into().ok()?,
        )
    }
}

pub(crate) fn render(template: &str, data: &[u8]) -> Result<Vec<u8>, DocError> {
    let world = DocWorld {
        main: Source::new(file_id("/main.typ"), template.to_owned()),
        data_id: file_id(DATA_PATH),
        data: Bytes::new(data.to_vec()),
        today: jiff::Zoned::now().date(),
    };
    let doc: PagedDocument = typst::compile(&world)
        .output
        .map_err(|errors| DocError::Template(messages(&errors)))?;
    let pdf = typst_pdf::pdf(&doc, &typst_pdf::PdfOptions::default())
        .map_err(|errors| DocError::Template(messages(&errors)));
    // Typst memoizes layout results; documents are rare here, so keeping
    // them would only hold memory (idle-memory budget, spec 4).
    comemo::evict(0);
    pdf
}

fn messages(errors: &[typst::diag::SourceDiagnostic]) -> String {
    errors
        .iter()
        .map(|e| e.message.to_string())
        .collect::<Vec<_>>()
        .join("; ")
}

//! Document routing for the Rust viewer. Rust-native media and text formats are
//! handled locally; PDF and Office formats are routed to the existing Rust
//! document engine daemon.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Image,
    Pdf,
    Word,
    Sheet,
    Slides,
    Text,
    Markdown,
    Html,
    Csv,
    Epub,
    Video,
    Unsupported,
}

impl DocumentKind {
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "svg" | "svgz" => {
                Self::Image
            }
            "pdf" => Self::Pdf,
            "docx" | "docm" | "doc" | "odt" | "rtf" => Self::Word,
            "xlsx" | "xlsm" | "ods" => Self::Sheet,
            "pptx" | "pptm" | "ppt" | "pot" | "potx" | "potm" | "pps" | "ppsx" | "ppsm" | "odp" | "fodp" => Self::Slides,
            "txt" | "log" => Self::Text,
            "md" | "markdown" => Self::Markdown,
            "html" | "htm" => Self::Html,
            "csv" | "tsv" => Self::Csv,
            "epub" => Self::Epub,
            "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "ogv" | "wmv" | "flv" | "3gp" | "ts" | "mts" | "m2ts" | "mpg" | "mpeg" => Self::Video,
            _ => Self::Unsupported,
        }
    }

    pub fn engine_kind(self) -> Option<&'static str> {
        match self {
            Self::Pdf => Some("pdf"),
            Self::Word => Some("word"),
            Self::Sheet => Some("sheet"),
            Self::Slides => Some("slides"),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "Image",
            Self::Pdf => "PDF",
            Self::Word => "Word / ODT",
            Self::Sheet => "Spreadsheet",
            Self::Slides => "Presentation",
            Self::Text => "Text",
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
            Self::Csv => "CSV / TSV",
            Self::Epub => "EPUB",
            Self::Video => "Video",
            Self::Unsupported => "Document",
        }
    }

    pub fn is_image(self) -> bool {
        self == Self::Image
    }

    pub fn is_paged(self) -> bool {
        matches!(self, Self::Pdf | Self::Word | Self::Slides)
    }

    pub fn is_pdf(self) -> bool {
        self == Self::Pdf
    }

    pub fn is_text_like(self) -> bool {
        matches!(self, Self::Text | Self::Markdown | Self::Html)
    }
}

use serde::Serialize;
use std::{fs::File, io::Read, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    Copy,
    Media,
    Image,
    Pdf,
    Data,
    Text,
    Document,
    DocumentPdf,
}

#[derive(Debug, Clone, Copy)]
pub struct Format {
    pub ext: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub aliases: &'static [&'static str],
}

macro_rules! format_defs {
    ($category:literal; $(($ext:literal, $name:literal $(, $alias:literal)*)),* $(,)?) => {
        &[$(Format { ext: $ext, name: $name, category: $category, aliases: &[$($alias),*] }),*]
    };
}

pub(crate) const IMAGES: &[Format] = format_defs!("Images";
    ("png", "PNG image", "apng"), ("jpg", "JPEG image", "jpeg", "jpe", "jfif"),
    ("webp", "WebP image"), ("avif", "AVIF image"), ("heic", "HEIF photo", "heif"),
    ("tiff", "TIFF image", "tif"), ("bmp", "Windows bitmap", "dib"),
    ("gif", "GIF image"), ("ico", "Windows icon"), ("svg", "SVG vector graphic")
);
pub(crate) const VIDEO: &[Format] = format_defs!("Video";
    ("mp4", "MPEG-4 video", "m4v"), ("mov", "QuickTime video"),
    ("mkv", "Matroska video"), ("webm", "WebM video"), ("avi", "AVI video"),
    ("mpeg", "MPEG video", "mpg", "vob"), ("wmv", "Windows Media Video", "asf"),
    ("ts", "Transport stream", "m2ts", "mts"), ("flv", "Flash video"), ("3gp", "3GPP video")
);
pub(crate) const AUDIO: &[Format] = format_defs!("Audio";
    ("mp3", "MP3 audio"), ("wav", "Waveform audio"), ("flac", "FLAC audio"),
    ("m4a", "MPEG-4 audio", "m4b"), ("aac", "AAC audio"),
    ("ogg", "Ogg Vorbis audio", "oga"), ("opus", "Opus audio"),
    ("aiff", "AIFF audio", "aif", "aifc"), ("wma", "Windows Media Audio"),
    ("alac", "Apple Lossless audio")
);
pub(crate) const DOCS: &[Format] = format_defs!("Documents";
    ("txt", "Plain text", "text", "log"), ("md", "Markdown", "markdown", "mdown"),
    ("docx", "Word document"), ("odt", "OpenDocument text"),
    ("rtf", "Rich Text Format"), ("html", "HTML document", "htm"),
    ("epub", "EPUB ebook"), ("pdf", "PDF document"), ("ipynb", "Jupyter notebook")
);
pub(crate) const DATA: &[Format] = format_defs!("Data";
    ("csv", "Comma-separated values"), ("tsv", "Tab-separated values"),
    ("json", "JSON document"), ("jsonl", "JSON Lines", "ndjson"),
    ("yaml", "YAML document", "yml"), ("xlsx", "Excel workbook"),
    ("ods", "OpenDocument spreadsheet"), ("xls", "Excel 97–2003 spreadsheet"),
    ("xlsb", "Excel binary workbook")
);

pub const TARGETS: &[&str] = &[
    "same", "png", "jpg", "webp", "avif", "heic", "tiff", "bmp", "gif", "ico", "mp4", "mov", "mkv",
    "webm", "avi", "mpeg", "wmv", "ts", "flv", "3gp", "mp3", "wav", "flac", "m4a", "aac", "ogg",
    "opus", "aiff", "wma", "txt", "md", "docx", "odt", "rtf", "html", "epub", "pdf", "csv", "tsv",
    "json", "jsonl", "yaml", "xlsx", "ods",
];

const CODE_EXTENSIONS: &str = "py pyw pyi js jsx mjs cjs ts-code tsx mts cts css scss sass less xml xsl xslt xhtml sql sh bash zsh fish ps1 bat cmd c h cpp hpp cc cs java kt kts go rs rb php swift lua r jl dart vue svelte toml ini cfg tex rst make cmake diff patch dockerfile srt vtt ass ssa";
pub(crate) const WORKBOOKS: &[&str] = &["xlsx", "xls", "xlsb", "ods"];
const TABLE_OUTPUTS: &[&str] = &["csv", "tsv", "xlsx", "ods"];
const STRUCTURED: &[&str] = &["json", "jsonl", "yaml"];

pub(crate) fn all_formats() -> impl Iterator<Item = &'static Format> {
    [IMAGES, VIDEO, AUDIO, DOCS, DATA].into_iter().flatten()
}

pub(crate) fn source_formats() -> impl Iterator<Item = &'static str> {
    all_formats()
        .map(|format| format.ext)
        .chain(CODE_EXTENSIONS.split_ascii_whitespace())
}

pub(crate) fn info(extension: &str) -> Option<&'static Format> {
    all_formats().find(|item| item.ext == extension)
}

pub fn normalize(extension: &str) -> String {
    let normalized = extension
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    all_formats()
        .find(|item| item.aliases.contains(&normalized.as_str()))
        .map(|item| item.ext.to_string())
        .unwrap_or(normalized)
}

pub(crate) fn original_extension(path: &Path) -> &str {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
}

pub fn source_format(path: &Path) -> String {
    if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
        if name.eq_ignore_ascii_case("dockerfile") {
            return "dockerfile".into();
        }
        if name.eq_ignore_ascii_case("makefile") {
            return "make".into();
        }
    }
    normalize(original_extension(path))
}

pub(crate) fn detect_source(path: &Path) -> String {
    let format = source_format(path);
    if format == "ts" {
        let mut sample = Vec::with_capacity(8192);
        if File::open(path)
            .and_then(|file| file.take(8192).read_to_end(&mut sample))
            .is_ok()
            && (sample.starts_with(&[0xff, 0xfe])
                || sample.starts_with(&[0xfe, 0xff])
                || (!sample.contains(&0) && std::str::from_utf8(&sample).is_ok()))
        {
            return "ts-code".into();
        }
    }
    format
}

pub(crate) fn known(extension: &str) -> bool {
    info(extension).is_some() || is_code(extension)
}

pub(crate) fn is_code(extension: &str) -> bool {
    CODE_EXTENSIONS
        .split_ascii_whitespace()
        .any(|item| item == extension)
}

pub(crate) fn imaged(extension: &str) -> bool {
    IMAGES.iter().any(|format| format.ext == extension)
}

pub(crate) fn is_video(extension: &str) -> bool {
    VIDEO.iter().any(|format| format.ext == extension)
}

pub(crate) fn is_audio(extension: &str) -> bool {
    AUDIO.iter().any(|format| format.ext == extension)
}

pub(crate) fn is_structured(extension: &str) -> bool {
    STRUCTURED.contains(&extension)
}

pub(crate) fn pandoc_format(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "md" => "markdown",
        "docx" => "docx",
        "odt" => "odt",
        "rtf" => "rtf",
        "html" => "html",
        "epub" => "epub",
        "ipynb" => "ipynb",
        _ => return None,
    })
}

pub(crate) fn route(source: &str, target: &str) -> Option<Engine> {
    if source == "gif" && target == "gif" {
        return Some(Engine::Media);
    }
    if source == "pdf" && matches!(target, "pdf" | "txt" | "png" | "jpg" | "webp" | "tiff") {
        return Some(Engine::Pdf);
    }
    if imaged(source) && (imaged(target) && target != "svg" || target == "pdf") {
        return Some(Engine::Image);
    }
    if (is_video(source) || source == "gif") && (is_video(target) || target == "gif") {
        return Some(Engine::Media);
    }
    if (is_video(source) || is_audio(source)) && is_audio(target) && target != "alac" {
        return Some(Engine::Media);
    }
    if DATA.iter().any(|format| format.ext == source)
        && (TABLE_OUTPUTS.contains(&target) || is_structured(target))
    {
        return Some(Engine::Data);
    }
    if source == "txt" && matches!(target, "txt" | "pdf" | "html") {
        return Some(Engine::Text);
    }
    if (pandoc_format(source).is_some() || source == "txt")
        && (pandoc_format(target).is_some() && target != "ipynb" || target == "txt")
    {
        return Some(Engine::Document);
    }
    if pandoc_format(source).is_some() && target == "pdf" {
        return Some(Engine::DocumentPdf);
    }
    if (is_code(source) && source == target)
        || (is_code(source) || is_structured(source) || matches!(source, "csv" | "tsv"))
            && matches!(target, "txt" | "html" | "pdf")
    {
        return Some(Engine::Text);
    }
    (source == target).then_some(Engine::Copy)
}

pub(crate) fn engine_description(
    engine: Engine,
    source: &str,
    target: &str,
) -> (&'static str, Option<&'static str>) {
    match engine {
        Engine::Copy => ("Copies the original bytes into a new file.", None),
        Engine::Media if target == "gif" => (
            "Creates an animated GIF.",
            Some("GIF output omits audio and subtitles."),
        ),
        Engine::Media if is_audio(target) => (
            "Uses the first audio stream.",
            Some("Video, subtitles, and artwork are omitted."),
        ),
        Engine::Media => ("Re-encodes the first video and audio streams.", None),
        Engine::Image => (
            "Uses one frame or page.",
            matches!(target, "jpg" | "bmp" | "pdf")
                .then_some("Transparency is flattened to white."),
        ),
        Engine::Pdf if target == "txt" => (
            "Extracts selectable text.",
            Some("Page layout and images are omitted. Scanned pages need OCR."),
        ),
        Engine::Pdf if target == "pdf" => ("Preserves or selects source pages.", None),
        Engine::Pdf => ("Renders the selected page at the chosen DPI.", None),
        Engine::Data if WORKBOOKS.contains(&source) => (
            "Exports values from a selected worksheet.",
            Some("Table exports omit formatting and formulas."),
        ),
        Engine::Data => (
            "Converts structured values or uses column names as object keys.",
            None,
        ),
        Engine::Text => ("Preserves the source as literal text.", None),
        Engine::Document => (
            "Converts document structure.",
            Some("Review formatting and embedded media."),
        ),
        Engine::DocumentPdf => (
            "Creates a PDF with fresh pagination.",
            Some("Image content and original layout are omitted."),
        ),
    }
}

pub(crate) fn formats(source: &str) -> Vec<&'static str> {
    let source = normalize(source);
    TARGETS
        .iter()
        .copied()
        .filter(|target| *target == "same" || route(&source, target).is_some())
        .collect()
}

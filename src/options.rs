use crate::{
    audio_profiles,
    registry::{Engine, WORKBOOKS},
    video_profiles,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub quality: u32,
    pub page: u32,
    pub dpi: u32,
    pub sheet: Option<String>,
    pub encoding: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_bitrate: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub preset: Option<String>,
    pub compression: Option<u32>,
    pub tiff_compression: Option<String>,
    pub lossless: bool,
    pub progressive: bool,
    pub recover: bool,
    pub bom: bool,
    pub compact: bool,
    pub copy: bool,
    pub video_bitrate: Option<u32>,
    pub keyframe_interval: Option<u32>,
    pub mp4_layout: Option<String>,
    pub preserve_metadata: bool,
    pub gif_colors: Option<u32>,
    pub gif_loop: Option<i32>,
    pub subsampling: Option<String>,
    pub alpha_quality: Option<u32>,
    pub optimize: bool,
    pub icc_profile: bool,
    pub icon_size: Option<String>,
    pub pdf_pages: Option<String>,
    pub pdf_version: Option<String>,
    pub paper_size: Option<String>,
    pub landscape: bool,
    pub pdf_font_size: Option<u32>,
    pub pdf_margin: Option<u32>,
    pub title: Option<String>,
    pub toc_depth: Option<u32>,
    pub chapter_level: Option<u32>,
    pub wrap_columns: Option<u32>,
    pub html_fragment: bool,
    pub output_encoding: Option<String>,
    pub line_ending: Option<String>,
    pub input_delimiter: Option<String>,
    pub delimiter: Option<String>,
    pub sheet_name: Option<String>,
    pub json_indent: Option<u32>,
    pub ascii_json: bool,
    pub yaml_indent: Option<u32>,
    pub yaml_flow: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            quality: 100,
            page: 1,
            dpi: 150,
            sheet: None,
            encoding: "utf-8-sig".into(),
            width: None,
            height: None,
            fps: None,
            video_codec: None,
            audio_codec: None,
            audio_bitrate: None,
            sample_rate: None,
            channels: None,
            preset: None,
            compression: None,
            tiff_compression: None,
            lossless: false,
            progressive: false,
            recover: false,
            bom: false,
            compact: false,
            copy: false,
            video_bitrate: None,
            keyframe_interval: None,
            mp4_layout: None,
            preserve_metadata: false,
            gif_colors: None,
            gif_loop: None,
            subsampling: None,
            alpha_quality: None,
            optimize: false,
            icc_profile: false,
            icon_size: None,
            pdf_pages: None,
            pdf_version: None,
            paper_size: None,
            landscape: false,
            pdf_font_size: None,
            pdf_margin: None,
            title: None,
            toc_depth: None,
            chapter_level: None,
            wrap_columns: None,
            html_fragment: false,
            output_encoding: None,
            line_ending: None,
            input_delimiter: None,
            delimiter: None,
            sheet_name: None,
            json_indent: None,
            ascii_json: false,
            yaml_indent: None,
            yaml_flow: false,
        }
    }
}

#[derive(Clone, Copy)]
pub struct OptionSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: &'static str,
    pub group: &'static str,
    pub range: Option<(f64, f64)>,
    pub choices: &'static [&'static str],
}

macro_rules! option {
    ($key:ident, $label:literal, $type:literal, $group:literal, $range:expr, $choices:expr) => {
        OptionSpec {
            name: stringify!($key),
            label: $label,
            kind: $type,
            group: $group,
            range: $range,
            choices: $choices,
        }
    };
}

pub const OPTIONS: &[OptionSpec] = &[
    option!(
        quality,
        "Quality (1–100)",
        "integer",
        "Output",
        Some((1.0, 100.0)),
        &[]
    ),
    option!(
        page,
        "Page or frame",
        "integer",
        "Source",
        Some((1.0, 100000.0)),
        &[]
    ),
    option!(
        dpi,
        "Resolution (DPI)",
        "integer",
        "Output",
        Some((36.0, 600.0)),
        &[]
    ),
    option!(
        sheet,
        "Worksheet name or number",
        "text",
        "Source",
        None,
        &[]
    ),
    option!(encoding, "Input text encoding", "text", "Source", None, &[]),
    option!(
        width,
        "Width (px)",
        "integer",
        "Output",
        Some((2.0, 8192.0)),
        &[]
    ),
    option!(
        height,
        "Height (px)",
        "integer",
        "Output",
        Some((2.0, 8192.0)),
        &[]
    ),
    option!(
        fps,
        "Frame rate (fps)",
        "number",
        "Output",
        Some((1.0, 120.0)),
        &[]
    ),
    option!(video_codec, "Encoder", "choice", "Output", None, &[]),
    option!(audio_codec, "Encoder", "choice", "Audio", None, &[]),
    option!(
        audio_bitrate,
        "Bit rate (kb/s)",
        "integer",
        "Audio",
        Some((32.0, 320.0)),
        &[]
    ),
    option!(
        sample_rate,
        "Sample rate (Hz)",
        "integer",
        "Audio",
        Some((8000.0, 192000.0)),
        &[]
    ),
    option!(
        channels,
        "Channels (1 or 2)",
        "integer",
        "Audio",
        Some((1.0, 2.0)),
        &[]
    ),
    option!(
        preset,
        "Encoding speed",
        "choice",
        "Output",
        None,
        &["veryfast", "fast", "medium", "slow"]
    ),
    option!(
        compression,
        "Compression level",
        "integer",
        "Output",
        Some((0.0, 12.0)),
        &[]
    ),
    option!(
        tiff_compression,
        "Compression",
        "choice",
        "Output",
        None,
        &["deflate", "lzw", "none"]
    ),
    option!(lossless, "Lossless WebP", "toggle", "Output", None, &[]),
    option!(
        progressive,
        "Progressive JPEG",
        "toggle",
        "Output",
        None,
        &[]
    ),
    option!(
        recover,
        "Skip damaged packets",
        "toggle",
        "Recovery",
        None,
        &[]
    ),
    option!(bom, "UTF-8 BOM for Excel", "toggle", "Output", None, &[]),
    option!(compact, "Compact JSON", "toggle", "Output", None, &[]),
    option!(copy, "Copy unchanged", "toggle", "File", None, &[]),
    option!(
        video_bitrate,
        "Bit rate (kb/s)",
        "integer",
        "Video",
        Some((64.0, 200000.0)),
        &[]
    ),
    option!(
        keyframe_interval,
        "Keyframe interval (frames)",
        "integer",
        "Video",
        Some((1.0, 3600.0)),
        &[]
    ),
    option!(
        mp4_layout,
        "Container layout",
        "choice",
        "File",
        None,
        &["fast-start", "standard", "fragmented"]
    ),
    option!(
        preserve_metadata,
        "Keep input metadata",
        "toggle",
        "File",
        None,
        &[]
    ),
    option!(
        gif_colors,
        "Palette colors",
        "integer",
        "Output",
        Some((4.0, 256.0)),
        &[]
    ),
    option!(
        gif_loop,
        "Repeat count (0 = forever)",
        "integer",
        "Output",
        Some((-1.0, 65535.0)),
        &[]
    ),
    option!(
        subsampling,
        "Chroma subsampling",
        "choice",
        "Output",
        None,
        &["4:4:4", "4:2:2", "4:2:0"]
    ),
    option!(
        alpha_quality,
        "Transparency quality",
        "integer",
        "Output",
        Some((0.0, 100.0)),
        &[]
    ),
    option!(optimize, "Optimize JPEG", "toggle", "Output", None, &[]),
    option!(
        icc_profile,
        "Keep embedded color profile",
        "toggle",
        "Output",
        None,
        &[]
    ),
    option!(
        icon_size,
        "Icon size (px)",
        "choice",
        "Output",
        None,
        &["16", "24", "32", "48", "64", "128", "256"]
    ),
    option!(pdf_pages, "Pages (e.g. 1,3-5)", "text", "Pages", None, &[]),
    option!(
        pdf_version,
        "PDF version",
        "choice",
        "Pages",
        None,
        &["1.4", "1.5", "1.6", "1.7"]
    ),
    option!(
        paper_size,
        "Paper size",
        "choice",
        "Layout",
        None,
        &["a4", "letter", "legal"]
    ),
    option!(
        landscape,
        "Landscape orientation",
        "toggle",
        "Layout",
        None,
        &[]
    ),
    option!(
        pdf_font_size,
        "Font size (pt)",
        "integer",
        "Layout",
        Some((6.0, 36.0)),
        &[]
    ),
    option!(
        pdf_margin,
        "Page margins (pt)",
        "integer",
        "Layout",
        Some((12.0, 120.0)),
        &[]
    ),
    option!(title, "Document title", "text", "Output", None, &[]),
    option!(
        toc_depth,
        "Contents depth",
        "integer",
        "Output",
        Some((1.0, 6.0)),
        &[]
    ),
    option!(
        chapter_level,
        "Split EPUB at heading level",
        "integer",
        "Output",
        Some((1.0, 6.0)),
        &[]
    ),
    option!(
        wrap_columns,
        "Wrap at column",
        "integer",
        "Output",
        Some((20.0, 300.0)),
        &[]
    ),
    option!(
        html_fragment,
        "HTML fragment",
        "toggle",
        "Output",
        None,
        &[]
    ),
    option!(
        output_encoding,
        "Output text encoding",
        "text",
        "Output",
        None,
        &[]
    ),
    option!(
        line_ending,
        "Line endings",
        "choice",
        "Output",
        None,
        &["lf", "crlf"]
    ),
    option!(
        input_delimiter,
        "Input delimiter",
        "choice",
        "Source",
        None,
        &["comma", "tab", "semicolon", "pipe"]
    ),
    option!(
        delimiter,
        "Output delimiter",
        "choice",
        "Output",
        None,
        &["comma", "tab", "semicolon", "pipe"]
    ),
    option!(
        sheet_name,
        "Output worksheet name",
        "text",
        "Output",
        None,
        &[]
    ),
    option!(
        json_indent,
        "JSON indentation",
        "integer",
        "Output",
        Some((0.0, 8.0)),
        &[]
    ),
    option!(
        ascii_json,
        "Escape non-ASCII characters",
        "toggle",
        "Output",
        None,
        &[]
    ),
    option!(
        yaml_indent,
        "YAML indentation",
        "integer",
        "Output",
        Some((2.0, 8.0)),
        &[]
    ),
    option!(yaml_flow, "YAML flow style", "toggle", "Output", None, &[]),
];

pub(crate) fn choices(spec: &OptionSpec, target: &str) -> Vec<&'static str> {
    let profiles = match spec.name {
        "audio_codec" => audio_profiles(target),
        "video_codec" => video_profiles(target),
        _ => return spec.choices.to_vec(),
    };
    profiles.iter().map(|(choice, _)| *choice).collect()
}

pub(crate) fn range(spec: &OptionSpec, target: &str) -> Option<(f64, f64)> {
    if spec.name == "compression" {
        return Some((
            0.,
            match target {
                "png" => 9.,
                "webp" => 6.,
                "avif" => 10.,
                _ => 12.,
            },
        ));
    }
    spec.range
}

pub fn settings(source: &str, target: &str, engine: Engine) -> Vec<&'static OptionSpec> {
    if engine == Engine::Copy {
        return OPTIONS
            .iter()
            .filter(|spec| source == target && spec.name == "copy")
            .collect();
    }
    let mut names = Vec::new();
    if source == target {
        names.push("copy");
    }
    match engine {
        Engine::Media => {
            let video = video_profiles(target);
            let audio = audio_profiles(target);
            if !video.is_empty() {
                names.extend([
                    "quality",
                    "video_bitrate",
                    "width",
                    "height",
                    "fps",
                    "keyframe_interval",
                ]);
                if video.len() > 1 {
                    names.push("video_codec");
                }
                if video
                    .iter()
                    .any(|item| matches!(item.1, "libx264" | "libx265"))
                {
                    names.push("preset");
                }
            } else if target == "gif" {
                names.extend(["width", "height", "fps", "gif_colors", "gif_loop"]);
            } else if audio.iter().any(|item| crate::lossy_audio(item.1)) {
                names.push("quality");
            }
            if !audio.is_empty() {
                names.extend(["sample_rate", "channels"]);
                if audio.len() > 1 {
                    names.push("audio_codec");
                }
                if audio.iter().any(|item| crate::lossy_audio(item.1)) {
                    names.push("audio_bitrate");
                }
            }
            if target == "flac" {
                names.push("compression");
            }
            if matches!(target, "mp4" | "mov") {
                names.push("mp4_layout");
            }
            names.extend(["recover", "preserve_metadata"]);
        }
        Engine::Pdf if target == "pdf" && source == "pdf" => {
            names.extend(["pdf_pages", "pdf_version"])
        }
        Engine::Image | Engine::Pdf if target != "txt" => {
            if target != "ico" {
                names.extend(["width", "height"]);
            }
            if source != "svg" {
                names.push("page");
            }
            if source == "pdf" || target == "pdf" {
                names.push("dpi");
            }
            if matches!(target, "jpg" | "webp" | "avif" | "heic" | "pdf") {
                names.push("quality");
            }
            if matches!(target, "jpg" | "png" | "tiff" | "webp" | "avif" | "heic") {
                names.push("icc_profile");
            }
            if matches!(target, "png" | "webp" | "avif") {
                names.push("compression");
            }
            names.extend(match target {
                "jpg" => &["progressive", "optimize", "subsampling"][..],
                "webp" => &["lossless", "alpha_quality"],
                "avif" => &["subsampling"],
                "tiff" => &["tiff_compression"],
                "gif" => &["gif_colors"],
                "ico" => &["icon_size"],
                _ => &[],
            });
        }
        Engine::Data => {
            if WORKBOOKS.contains(&source) {
                names.push("sheet");
            }
            if matches!(source, "csv" | "tsv") {
                names.push("input_delimiter");
            }
            names.extend(match target {
                "csv" | "tsv" => &["bom", "delimiter", "output_encoding", "line_ending"][..],
                "json" => &["compact", "json_indent", "ascii_json", "line_ending"],
                "jsonl" => &["ascii_json", "line_ending"],
                "yaml" => &["yaml_indent", "yaml_flow", "line_ending"],
                "xlsx" | "ods" => &["sheet_name"],
                _ => &[],
            });
        }
        Engine::Text | Engine::Document | Engine::DocumentPdf => {
            if matches!(target, "html" | "epub" | "docx" | "odt" | "pdf") {
                names.push("title");
            }
            if target == "html" {
                names.push("html_fragment");
            }
            if engine == Engine::Document {
                if matches!(target, "html" | "epub" | "docx" | "odt") {
                    names.push("toc_depth");
                }
                if matches!(target, "md" | "txt" | "html") {
                    names.push("wrap_columns");
                }
            }
            if target == "epub" {
                names.push("chapter_level");
            }
            if target == "pdf" {
                names.extend(["paper_size", "landscape", "pdf_font_size", "pdf_margin"]);
            }
        }
        _ => {}
    }
    let same_text = engine == Engine::Text && source == target;
    if target == "txt"
        || same_text
        || matches!(engine, Engine::Document | Engine::Text)
            && matches!(target, "md" | "html" | "rtf")
    {
        names.push("line_ending");
    }
    if target == "txt" || same_text {
        names.push("output_encoding");
    }
    if matches!(
        engine,
        Engine::Data | Engine::Document | Engine::DocumentPdf | Engine::Text
    ) && !WORKBOOKS.contains(&source)
        && !matches!(source, "docx" | "odt" | "epub" | "pdf")
    {
        names.push("encoding");
    }
    OPTIONS
        .iter()
        .filter(|spec| names.contains(&spec.name))
        .collect()
}

impl Options {
    pub fn eol<'a>(&self, default: &'a str) -> &'a str {
        match self.line_ending.as_deref() {
            Some("lf") => "\n",
            Some("crlf") => "\r\n",
            _ => default,
        }
    }

    pub(crate) fn validate(&self, source: &str, target: &str, engine: Engine) -> Result<()> {
        let defaults = serde_json::to_value(Self::default())?;
        let values = serde_json::to_value(self)?;
        let capabilities = settings(source, target, engine);
        for spec in OPTIONS {
            let value = &values[spec.name];
            if value == &defaults[spec.name] {
                continue;
            }
            if engine == Engine::Copy || self.copy {
                ensure!(
                    spec.name == "copy",
                    "Copy unchanged cannot be combined with conversion settings."
                );
                continue;
            }
            ensure!(
                capabilities.iter().any(|item| item.name == spec.name),
                "{} does not apply to this conversion.",
                spec.label
            );
            if let Some((low, high)) = range(spec, target) {
                ensure!(
                    value.as_f64().is_some_and(|v| (low..=high).contains(&v)),
                    "{} must be from {low} to {high}.",
                    spec.label
                );
            }
            if matches!(spec.kind, "text" | "choice") {
                ensure!(
                    value.as_str().is_some_and(|v| !v.trim().is_empty()),
                    "{} cannot be blank.",
                    spec.label
                );
            }
            let allowed = choices(spec, target);
            if !allowed.is_empty() {
                ensure!(
                    value.as_str().is_some_and(|v| allowed.contains(&v)),
                    "{} must be one of {}.",
                    spec.label,
                    allowed.join(", ")
                );
            }
        }
        crate::text::encoding(&self.encoding)?;
        if let Some(label) = &self.output_encoding {
            crate::text::encoding(label)?;
        }
        if self.bom
            && let Some(label) = &self.output_encoding
        {
            ensure!(
                matches!(
                    label.to_ascii_lowercase().as_str(),
                    "utf-8" | "utf8" | "utf-8-sig"
                ),
                "A UTF-8 BOM requires UTF-8 output."
            );
        }
        ensure!(
            !self.compact || self.json_indent.is_none(),
            "Choose compact JSON or indentation."
        );
        ensure!(
            !self.lossless || self.alpha_quality.is_none(),
            "Transparency quality applies to lossy WebP."
        );
        ensure!(
            !self.html_fragment || (self.title.is_none() && self.toc_depth.is_none()),
            "A title or table of contents requires a complete HTML document."
        );
        ensure!(
            self.video_bitrate.is_none() || self.quality == 100,
            "Choose a video bit rate or custom quality."
        );
        if engine == Engine::Media {
            let codec =
                crate::encoder(audio_profiles(target), self.audio_codec.as_deref()).unwrap_or("");
            ensure!(
                self.audio_bitrate.is_none() || crate::lossy_audio(codec),
                "The selected audio codec does not accept a bit rate."
            );
            if codec.is_empty() {
                ensure!(
                    self.channels.is_none() && self.sample_rate.is_none(),
                    "Audio is disabled for this target."
                );
            }
            if codec == "libopus" {
                ensure!(
                    self.sample_rate
                        .is_none_or(|value| [8000, 12000, 16000, 24000, 48000].contains(&value)),
                    "Choose a supported Opus sample rate."
                );
            }
        }
        Ok(())
    }
}

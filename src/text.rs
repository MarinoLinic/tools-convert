use crate::{Engine, Job, Options, command, registry, run_command};
use anyhow::{Context, Result, bail, ensure};
use encoding_rs::Encoding;
use krilla::{
    Document,
    geom::Point,
    page::PageSettings,
    text::{Font, TextDirection},
};
use serde_json::{Map, Value, json};
use std::{
    borrow::Cow,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Clone, Copy)]
pub enum TextEncoding {
    Utf8(bool),
    Utf16 { big_endian: bool, bom: bool },
    Latin1,
    Ascii,
    Other(&'static Encoding),
}

pub fn encoding(name: &str) -> Result<TextEncoding> {
    let normalized = name.trim().to_ascii_lowercase().replace('_', "-");
    Ok(match normalized.as_str() {
        "utf8" | "utf-8" => TextEncoding::Utf8(false),
        "utf-8-sig" | "utf8-sig" => TextEncoding::Utf8(true),
        "utf-16" | "utf16" => TextEncoding::Utf16 {
            big_endian: false,
            bom: true,
        },
        "utf-16-le" | "utf-16le" | "utf16le" => TextEncoding::Utf16 {
            big_endian: false,
            bom: false,
        },
        "utf-16-be" | "utf-16be" | "utf16be" => TextEncoding::Utf16 {
            big_endian: true,
            bom: false,
        },
        "latin-1" | "latin1" | "iso-8859-1" => TextEncoding::Latin1,
        "ascii" | "us-ascii" => TextEncoding::Ascii,
        name => TextEncoding::Other(
            Encoding::for_label(name.as_bytes())
                .with_context(|| format!("Unknown text encoding: {name}"))?,
        ),
    })
}

impl TextEncoding {
    pub fn is_utf8(self) -> bool {
        matches!(self, Self::Utf8(_))
    }
    pub fn is_utf16(self) -> bool {
        matches!(self, Self::Utf16 { .. })
    }

    pub fn bom(self, requested: bool) -> &'static [u8] {
        match self {
            Self::Utf8(value) if value || requested => &[0xef, 0xbb, 0xbf],
            Self::Utf16 {
                big_endian: true,
                bom: true,
            } => &[0xfe, 0xff],
            Self::Utf16 {
                big_endian: false,
                bom: true,
            } => &[0xff, 0xfe],
            _ => &[],
        }
    }

    pub fn decode(self, bytes: &[u8], at_start: bool) -> Result<Cow<'_, str>> {
        match self {
            Self::Utf8(bom) => Ok(Cow::Borrowed(
                std::str::from_utf8(if bom && at_start {
                    bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)
                } else {
                    bytes
                })
                .context("Input is not valid UTF-8")?,
            )),
            Self::Ascii => {
                ensure!(bytes.is_ascii(), "Input contains non-ASCII bytes.");
                Ok(Cow::Borrowed(std::str::from_utf8(bytes)?))
            }
            Self::Latin1 => Ok(Cow::Owned(
                bytes.iter().map(|byte| char::from(*byte)).collect(),
            )),
            Self::Other(codec) => codec
                .decode_without_bom_handling_and_without_replacement(bytes)
                .context("Input bytes do not match the selected encoding."),
            Self::Utf16 { big_endian, bom } => {
                ensure!(
                    bytes.len().is_multiple_of(2),
                    "UTF-16 input contains an incomplete code unit."
                );
                let (big_endian, bytes) = if bom && at_start {
                    if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
                        (true, bytes)
                    } else if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
                        (false, bytes)
                    } else {
                        bail!(
                            "UTF-16 input requires a byte order mark; select UTF-16 LE or BE for data without one."
                        );
                    }
                } else {
                    (big_endian, bytes)
                };
                let code_units = bytes.chunks_exact(2).map(|pair| {
                    let units = [pair[0], pair[1]];
                    if big_endian {
                        u16::from_be_bytes(units)
                    } else {
                        u16::from_le_bytes(units)
                    }
                });
                Ok(Cow::Owned(
                    char::decode_utf16(code_units).collect::<std::result::Result<String, _>>()?,
                ))
            }
        }
    }

    pub fn encode(self, text: &str) -> Result<Cow<'_, [u8]>> {
        match self {
            Self::Utf8(_) => Ok(Cow::Borrowed(text.as_bytes())),
            Self::Ascii => {
                ensure!(
                    text.is_ascii(),
                    "The output cannot be represented as ASCII."
                );
                Ok(Cow::Borrowed(text.as_bytes()))
            }
            Self::Latin1 => text
                .chars()
                .map(|character| {
                    u8::try_from(u32::from(character))
                        .context("The output cannot be represented as Latin-1.")
                })
                .collect::<Result<Vec<_>>>()
                .map(Cow::Owned),
            Self::Other(codec) => {
                let (bytes, _, invalid) = codec.encode(text);
                ensure!(
                    !invalid,
                    "The output cannot be represented in the selected encoding."
                );
                Ok(bytes)
            }
            Self::Utf16 { big_endian, .. } => Ok(Cow::Owned(
                text.encode_utf16()
                    .flat_map(|unit| {
                        if big_endian {
                            unit.to_be_bytes()
                        } else {
                            unit.to_le_bytes()
                        }
                    })
                    .collect(),
            )),
        }
    }
}

pub fn escape_markup(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(character),
        }
    }
    output
}

pub(crate) fn write_encoded(path: &Path, text: &str, options: &Options) -> Result<()> {
    let encoding = encoding(options.output_encoding.as_deref().unwrap_or("utf-8"))?;
    let mut file = fs::File::create(path)?;
    file.write_all(encoding.bom(false))?;
    file.write_all(&encoding.encode(text)?)?;
    Ok(())
}

pub(crate) fn line_endings<'a>(text: &'a str, options: &Options) -> Cow<'a, str> {
    if options.line_ending.is_none() {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(
            text.replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\n', options.eol("\n")),
        )
    }
}

pub(crate) fn convert(source: &Path, destination: &Path, job: &Job) -> Result<()> {
    let bytes = fs::read(source)?;
    let decoded = encoding(&job.options.encoding)?.decode(&bytes, true)?;
    if job.target == "pdf" {
        return render_pdf(&decoded, destination, &job.options, &job.source.label());
    }
    let text = line_endings(&decoded, &job.options);
    if job.target == "html" {
        let literal = escape_markup(&text);
        let eol = job.options.eol("\n");
        let html = if job.options.html_fragment {
            format!("<pre>{literal}</pre>{eol}")
        } else {
            let title = job
                .options
                .title
                .clone()
                .unwrap_or_else(|| short_label(job));
            let title = escape_markup(&title);
            format!(
                r#"<!doctype html>{eol}<html lang="en"><meta charset="utf-8"><title>{title}</title><style>body{{margin:2em}}pre{{white-space:pre-wrap;overflow-wrap:anywhere}}</style><body><pre>{eol}{literal}</pre></body></html>{eol}"#
            )
        };
        return write_encoded(destination, &html, &job.options);
    }
    write_encoded(destination, &text, &job.options)
}

fn short_label(job: &Job) -> String {
    Path::new(&job.source.label())
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "File Convert".into())
}

pub(crate) fn convert_document(
    source: &Path,
    destination: &Path,
    job: &Job,
) -> Result<Map<String, Value>> {
    let stage = destination
        .parent()
        .context("Document stage has no folder")?
        .canonicalize()?;
    let mut source = source.canonicalize()?;
    let fmt = job.source_format.as_str();
    let target = job.target.as_str();
    let options = &job.options;
    let input_format = match fmt {
        "txt" => {
            let bytes = fs::read(&source)?;
            let literal = encoding(&options.encoding)?.decode(&bytes, true)?;
            source = stage.join("literal.json");
            fs::write(
                &source,
                serde_json::to_vec(&json!({
                    "pandoc-api-version": [1, 23, 1],
                    "meta": {},
                    "blocks": [{"t": "CodeBlock", "c": [["", [], []], literal]}]
                }))?,
            )?;
            "json"
        }
        "md" => "markdown-raw_html-raw_tex",
        _ => registry::pandoc_format(fmt).context("Unsupported Pandoc input format")?,
    };
    if matches!(fmt, "md" | "rtf" | "html" | "ipynb") && options.encoding != "utf-8-sig" {
        let bytes = fs::read(&source)?;
        let literal = encoding(&options.encoding)?.decode(&bytes, true)?;
        source = stage.join(format!("document-input.{fmt}"));
        fs::write(&source, literal.as_bytes())?;
    }
    let intermediate =
        job.engine == Engine::DocumentPdf || (target == "txt" && options.output_encoding.is_some());
    let output = if intermediate {
        stage.join("document-text.txt")
    } else {
        stage.join(
            destination
                .file_name()
                .context("Document stage has no filename")?,
        )
    };
    let output_format = if matches!(target, "txt" | "pdf") {
        "plain"
    } else {
        registry::pandoc_format(target).context("Unsupported Pandoc output format")?
    };
    let mut cmd = command("pandoc")?;
    cmd.current_dir(&stage)
        .arg("--sandbox")
        .arg(format!("--from={input_format}"))
        .arg(format!("--to={output_format}"))
        .arg(if options.wrap_columns.is_some() {
            "--wrap=auto"
        } else {
            "--wrap=none"
        })
        .arg("--output")
        .arg(&output)
        .arg(&source);
    if let Some(columns) = options.wrap_columns {
        cmd.arg(format!("--columns={columns}"));
    }
    if let Some(eol) = &options.line_ending {
        cmd.arg(format!("--eol={eol}"));
    }
    if target == "rtf" || target == "html" && !options.html_fragment {
        cmd.arg("--standalone");
    }
    let title = options.title.clone().unwrap_or_else(|| short_label(job));
    if target == "html" && !options.html_fragment {
        cmd.arg("--metadata").arg(format!("pagetitle={title}"));
    } else if target == "epub" || matches!(target, "docx" | "odt") && options.title.is_some() {
        cmd.arg("--metadata").arg(format!("title={title}"));
    }
    if let Some(depth) = options.toc_depth {
        cmd.arg("--toc").arg(format!("--toc-depth={depth}"));
    }
    if let Some(level) = options.chapter_level {
        cmd.arg(format!("--split-level={level}"));
    }
    let result = run_command(&mut cmd)?;
    if target == "pdf" {
        render_pdf(&fs::read_to_string(output)?, destination, options, &title)?;
    } else if intermediate {
        write_encoded(destination, &fs::read_to_string(output)?, options)?;
    }
    let mut details = Map::new();
    let message = String::from_utf8_lossy(&result.stderr);
    if !message.trim().is_empty() {
        details.insert("engine_messages".into(), message.trim().into());
    }
    Ok(details)
}

static PDF_FONT: OnceLock<std::result::Result<Font, String>> = OnceLock::new();

fn font() -> Result<&'static Font> {
    let font = PDF_FONT.get_or_init(|| {
        if let Some(path) = std::env::var_os("FILE_CONVERT_PDF_FONT") {
            let data = fs::read(PathBuf::from(path)).map_err(|error| error.to_string())?;
            return Font::new(data.into(), 0)
                .ok_or_else(|| "The configured PDF font could not be loaded.".into());
        }
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let families = [
            fontdb::Family::Name("Consolas"),
            fontdb::Family::Name("DejaVu Sans Mono"),
            fontdb::Family::Name("Menlo"),
            fontdb::Family::Name("Liberation Mono"),
            fontdb::Family::Monospace,
        ];
        let face = db.query(&fontdb::Query {
            families: &families,
            ..fontdb::Query::default()
        });
        face.and_then(|id| {
            db.with_face_data(id, |bytes, index| Font::new(bytes.to_owned().into(), index))
                .flatten()
        })
        .ok_or_else(|| "Install a monospace font or set FILE_CONVERT_PDF_FONT.".into())
    });
    font.as_ref().map_err(|error| anyhow::anyhow!("{error}"))
}

fn wrap_line(input: &str, width: usize) -> Vec<String> {
    let expanded = input.replace('\t', "    ");
    let mut rest = expanded.as_str();
    let mut result = Vec::new();
    while let Some((offset, _)) = rest.char_indices().nth(width) {
        let cut = rest[..offset]
            .rfind(' ')
            .map_or(offset, |offset| offset + 1);
        let (segment, tail) = rest.split_at(cut);
        result.push(segment.into());
        rest = tail;
    }
    result.push(rest.into());
    result
}

pub(crate) fn render_pdf(
    body: &str,
    destination: &Path,
    options: &Options,
    label: &str,
) -> Result<()> {
    let mono = font()?;
    let (mut width, mut height) = match options.paper_size.as_deref() {
        Some("letter") => (612., 792.),
        Some("legal") => (612., 1008.),
        _ => (595.28, 841.89),
    };
    if options.landscape {
        std::mem::swap(&mut width, &mut height);
    }
    let margin = options.pdf_margin.unwrap_or(44) as f32;
    let size = options.pdf_font_size.unwrap_or(10) as f32;
    let step = size * 1.4;
    let columns = ((width - 2. * margin) / (size * 0.65)).max(1.) as usize;
    let rows = ((height - 2. * margin) / step).max(1.) as usize;
    let mut lines = body
        .lines()
        .flat_map(|line| wrap_line(line, columns))
        .peekable();
    let mut document = Document::new();
    document.set_metadata(
        krilla::metadata::Metadata::new()
            .title(options.title.as_deref().unwrap_or(label).to_owned()),
    );
    loop {
        let mut page = document.start_page_with(
            PageSettings::from_wh(width, height).context("Invalid PDF paper size")?,
        );
        let mut surface = page.surface();
        for (index, line) in lines.by_ref().take(rows).enumerate() {
            surface.draw_text(
                Point::from_xy(margin, margin + size + step * index as f32),
                mono.clone(),
                size,
                &line,
                false,
                TextDirection::Auto,
            );
        }
        surface.finish();
        page.finish();
        if lines.peek().is_none() {
            break;
        }
    }
    let pdf = document
        .finish()
        .map_err(|error| anyhow::anyhow!("Create PDF: {error:?}"))?;
    fs::write(destination, pdf)?;
    Ok(())
}

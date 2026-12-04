use crate::{Job, Options, command, run_command, text};
use anyhow::{Context, Result, bail, ensure};
use image::{
    AnimationDecoder, DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader,
    RgbaImage,
};
use pdfium_render::prelude::*;
use serde_json::{Map, Value, json};
use std::{
    borrow::Cow,
    fs::{self, File},
    io::{BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();
pub(crate) static PDF_SLOT: Mutex<()> = Mutex::new(());
static RASTER_SLOT: Mutex<()> = Mutex::new(());
const MAX_PIXELS: u64 = 40_000_000;

pub(crate) fn pdfium() -> Result<&'static Pdfium> {
    PDFIUM
        .get_or_init(|| {
            let bindings = if let Some(configured) = std::env::var_os("FILE_CONVERT_PDFIUM") {
                Pdfium::bind_to_library(&PathBuf::from(configured))
            } else {
                let bundled = std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|parent| parent.join("engines")))
                    .map(|directory| Pdfium::pdfium_platform_library_name_at_path(&directory))
                    .filter(|path| path.is_file());
                match bundled {
                    Some(path) => Pdfium::bind_to_library(&path),
                    None => Pdfium::bind_to_system_library(),
                }
            };
            bindings.map(Pdfium::new).map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| anyhow::anyhow!("Load PDFium: {error}"))
}

pub(crate) fn pdfium_available() -> bool {
    pdfium().is_ok()
}

pub(crate) fn check_dimensions(width: u32, height: u32) -> Result<()> {
    ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MAX_PIXELS,
        "The image exceeds 40 megapixels. Reduce its dimensions or DPI."
    );
    Ok(())
}

fn decode_tiff(
    path: &Path,
    page: u32,
    keep_profile: bool,
) -> Result<(DynamicImage, Option<Vec<u8>>)> {
    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::{ColorType, tags::Tag};
    let mut decoder = Decoder::new(BufReader::new(File::open(path)?))?;
    decoder
        .seek_to_image((page - 1) as usize)
        .with_context(|| format!("TIFF page {page} is unavailable"))?;
    let (width, height) = decoder.dimensions()?;
    check_dimensions(width, height)?;
    let color = decoder.colortype()?;
    let icc = if keep_profile {
        decoder.get_tag_u8_vec(Tag::IccProfile).ok()
    } else {
        None
    };
    let result = match (color, decoder.read_image()?) {
        (ColorType::Gray(8), DecodingResult::U8(pixels)) => DynamicImage::ImageLuma8(
            image::ImageBuffer::from_raw(width, height, pixels)
                .context("Invalid TIFF grayscale data")?,
        ),
        (ColorType::GrayA(8), DecodingResult::U8(pixels)) => DynamicImage::ImageLumaA8(
            image::ImageBuffer::from_raw(width, height, pixels)
                .context("Invalid TIFF grayscale data")?,
        ),
        (ColorType::RGB(8), DecodingResult::U8(pixels)) => DynamicImage::ImageRgb8(
            image::ImageBuffer::from_raw(width, height, pixels).context("Invalid TIFF RGB data")?,
        ),
        (ColorType::RGBA(8), DecodingResult::U8(pixels)) => DynamicImage::ImageRgba8(
            image::ImageBuffer::from_raw(width, height, pixels).context("Invalid TIFF RGB data")?,
        ),
        (ColorType::Gray(16), DecodingResult::U16(pixels)) => DynamicImage::ImageLuma16(
            image::ImageBuffer::from_raw(width, height, pixels)
                .context("Invalid TIFF grayscale data")?,
        ),
        (ColorType::GrayA(16), DecodingResult::U16(pixels)) => DynamicImage::ImageLumaA16(
            image::ImageBuffer::from_raw(width, height, pixels)
                .context("Invalid TIFF grayscale data")?,
        ),
        (ColorType::RGB(16), DecodingResult::U16(pixels)) => DynamicImage::ImageRgb16(
            image::ImageBuffer::from_raw(width, height, pixels).context("Invalid TIFF RGB data")?,
        ),
        (ColorType::RGBA(16), DecodingResult::U16(pixels)) => DynamicImage::ImageRgba16(
            image::ImageBuffer::from_raw(width, height, pixels).context("Invalid TIFF RGB data")?,
        ),
        _ => bail!("This TIFF page uses an unsupported color format."),
    };
    Ok((result, icc))
}

fn decode_svg(path: &Path, options: &Options) -> Result<DynamicImage> {
    use resvg::{tiny_skia, usvg};
    let mut config = usvg::Options::default();
    config.fontdb_mut().load_system_fonts();
    // Allow embedded data and decline external filesystem or URL assets.
    config.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let bytes = fs::read(path)?;
    let tree = usvg::Tree::from_data(&bytes, &config)?;
    let size = tree.size();
    let bounds = (
        options.width.unwrap_or(2048) as f32,
        options.height.unwrap_or(2048) as f32,
    );
    let limit = if options.width.is_some() || options.height.is_some() {
        (bounds.0 / size.width()).min(bounds.1 / size.height())
    } else {
        (bounds.0 / size.width())
            .min(bounds.1 / size.height())
            .min(1.)
    };
    let (width, height) = (
        (size.width() * limit).round().max(1.) as u32,
        (size.height() * limit).round().max(1.) as u32,
    );
    check_dimensions(width, height)?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).context("Allocate SVG raster")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(limit, limit),
        &mut pixmap.as_mut(),
    );
    let mut pixels = pixmap.take();
    for color in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(color[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut color[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Ok(DynamicImage::ImageRgba8(
        RgbaImage::from_raw(width, height, pixels).context("Invalid SVG raster")?,
    ))
}

fn ffmpeg_image(path: &Path, target: &Path, options: &Options) -> Result<()> {
    let mut cmd = command("ffmpeg")?;
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "mov,mp4,m4a,3gp,3g2,mj2,png_pipe,matroska,image2,av1,hevc",
    ])
    .arg("-i")
    .arg(path.canonicalize()?)
    .args(["-frames:v", "1", "-threads", "2", "-n"]);
    if target.extension().is_some_and(|ext| ext == "avif") {
        let pixel = match options.subsampling.as_deref() {
            Some("4:4:4") => "yuv444p",
            Some("4:2:2") => "yuv422p",
            _ => "yuv420p",
        };
        let crf = ((100 - options.quality) as f32 * 0.58).round() as u8;
        let effort = 10 - options.compression.unwrap_or(4);
        cmd.args([
            "-c:v",
            "libaom-av1",
            "-still-picture",
            "1",
            "-pix_fmt",
            pixel,
        ])
        .arg("-crf")
        .arg(crf.to_string())
        .arg("-cpu-used")
        .arg(effort.min(8).to_string());
    }
    cmd.arg(
        target
            .parent()
            .context("Missing stage folder")?
            .canonicalize()?
            .join(target.file_name().context("Missing image name")?),
    );
    run_command(&mut cmd)?;
    Ok(())
}

fn decode(source: &Path, job: &Job, stage: &Path) -> Result<(DynamicImage, Option<Vec<u8>>)> {
    let options = &job.options;
    let fmt = job.source_format.as_str();
    if fmt == "svg" {
        return Ok((decode_svg(source, options)?, None));
    }
    if fmt == "tiff" && options.page != 1 {
        return decode_tiff(source, options.page, options.icc_profile);
    }
    if fmt == "gif" && options.page != 1 {
        let decoder = image::codecs::gif::GifDecoder::new(BufReader::new(File::open(source)?))?;
        let (width, height) = decoder.dimensions();
        check_dimensions(width, height)?;
        let frame = decoder
            .into_frames()
            .nth((options.page - 1) as usize)
            .with_context(|| format!("GIF frame {} is unavailable.", options.page))??;
        return Ok((DynamicImage::ImageRgba8(frame.into_buffer()), None));
    }
    if fmt == "heic" {
        return crate::heif::decode(source, options.page, options.icc_profile);
    }
    if fmt == "avif" {
        ensure!(
            options.page == 1,
            "Only the first frame of this AVIF is supported."
        );
        let decoded = stage.join("decoded.png");
        ffmpeg_image(source, &decoded, options)?;
        return decode_native(&decoded, "png", options.icc_profile);
    }
    ensure!(
        options.page == 1,
        "This input has only one supported page or frame."
    );
    decode_native(source, fmt, options.icc_profile)
}

fn decode_native(
    path: &Path,
    fmt: &str,
    keep_profile: bool,
) -> Result<(DynamicImage, Option<Vec<u8>>)> {
    let mut reader = ImageReader::new(BufReader::new(File::open(path)?));
    if let Some(format) = ImageFormat::from_extension(fmt) {
        reader.set_format(format);
    } else {
        reader = reader.with_guessed_format()?;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(40000);
    limits.max_image_height = Some(40000);
    limits.max_alloc = Some(MAX_PIXELS * 8);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    check_dimensions(width, height)?;
    let orientation = decoder.orientation()?;
    let icc = if keep_profile {
        decoder.icc_profile()?
    } else {
        None
    };
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok((image, icc))
}

fn flatten(image: &DynamicImage) -> image::RgbImage {
    let image = image.to_rgba8();
    image::ImageBuffer::from_fn(image.width(), image.height(), |x, y| {
        let rgba = image.get_pixel(x, y).0;
        let alpha = u16::from(rgba[3]);
        image::Rgb(std::array::from_fn(|channel| {
            ((u16::from(rgba[channel]) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
        }))
    })
}

fn resize(image: DynamicImage, width: Option<u32>, height: Option<u32>) -> DynamicImage {
    if width.is_none() && height.is_none() {
        return image;
    }
    image.resize(
        width.unwrap_or(8192),
        height.unwrap_or(8192),
        image::imageops::FilterType::Lanczos3,
    )
}

fn jpeg_bytes(image: &DynamicImage, options: &Options, profile: Option<&[u8]>) -> Result<Vec<u8>> {
    let pixels = flatten(image);
    let mut bytes = Vec::new();
    let mut jpeg = jpeg_encoder::Encoder::new(&mut bytes, options.quality as u8);
    jpeg.set_progressive(options.progressive);
    jpeg.set_optimized_huffman_tables(options.optimize);
    let subsampling = match options.subsampling.as_deref() {
        Some("4:4:4") => jpeg_encoder::SamplingFactor::F_1_1,
        Some("4:2:2") => jpeg_encoder::SamplingFactor::F_2_1,
        _ => jpeg_encoder::SamplingFactor::F_2_2,
    };
    jpeg.set_sampling_factor(subsampling);
    if let Some(profile) = profile {
        jpeg.add_icc_profile(profile)?;
    }
    jpeg.encode(
        pixels.as_raw(),
        u16::try_from(pixels.width())?,
        u16::try_from(pixels.height())?,
        jpeg_encoder::ColorType::Rgb,
    )?;
    Ok(bytes)
}

fn write_png(
    target: &Path,
    image: &DynamicImage,
    level: Option<u32>,
    profile: Option<&[u8]>,
) -> Result<()> {
    let file = BufWriter::new(File::create(target)?);
    let pixels = image.to_rgba8();
    let mut info = png::Info::with_size(pixels.width(), pixels.height());
    info.color_type = png::ColorType::Rgba;
    info.bit_depth = png::BitDepth::Eight;
    info.icc_profile = profile.map(Cow::Borrowed);
    let mut encoder = png::Encoder::with_info(file, info)?;
    if let Some(level) = level {
        encoder.set_deflate_compression(png::DeflateCompression::Level(level as u8));
    }
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels.as_raw())?;
    writer.finish()?;
    Ok(())
}

fn write_tiff(
    target: &Path,
    image: &DynamicImage,
    options: &Options,
    profile: Option<&[u8]>,
) -> Result<()> {
    use tiff::encoder::{Compression, DeflateLevel, TiffEncoder, colortype};
    let compression = match options.tiff_compression.as_deref() {
        Some("none") => Compression::Uncompressed,
        Some("lzw") => Compression::Lzw,
        _ => Compression::Deflate(DeflateLevel::Balanced),
    };
    let mut encoder =
        TiffEncoder::new(BufWriter::new(File::create(target)?))?.with_compression(compression);
    let image = image.to_rgba8();
    let mut writer = encoder.new_image::<colortype::RGBA8>(image.width(), image.height())?;
    if let Some(profile) = profile {
        writer
            .encoder()
            .write_tag(tiff::tags::Tag::IccProfile, profile)?;
    }
    writer.write_data(image.as_raw())?;
    Ok(())
}

fn webp_icc(bytes: &[u8], profile: &[u8], dims: (u32, u32), alpha: bool) -> Vec<u8> {
    let mut output = bytes[..12].to_vec();
    let mut rest = &bytes[12..];
    if rest.starts_with(b"VP8X") && rest.len() >= 18 {
        let mut extended = rest[..18].to_vec();
        extended[8] |= 0x20;
        output.extend_from_slice(&extended);
        rest = &rest[18..];
    } else {
        output.extend_from_slice(b"VP8X");
        output.extend_from_slice(&10_u32.to_le_bytes());
        output.extend_from_slice(&[if alpha { 0x30 } else { 0x20 }, 0, 0, 0]);
        output.extend_from_slice(&(dims.0 - 1).to_le_bytes()[..3]);
        output.extend_from_slice(&(dims.1 - 1).to_le_bytes()[..3]);
    }
    output.extend_from_slice(b"ICCP");
    output.extend_from_slice(&(profile.len() as u32).to_le_bytes());
    output.extend_from_slice(profile);
    if !profile.len().is_multiple_of(2) {
        output.push(0);
    }
    output.extend_from_slice(rest);
    let size = output.len() as u32 - 8;
    output[4..8].copy_from_slice(&size.to_le_bytes());
    output
}

fn write_webp(
    target: &Path,
    image: &DynamicImage,
    options: &Options,
    profile: Option<&[u8]>,
) -> Result<()> {
    let rgba = image.to_rgba8();
    let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
    let mut config =
        webp::WebPConfig::new().map_err(|_| anyhow::anyhow!("Initialize WebP configuration"))?;
    config.quality = options.quality as f32;
    config.lossless = i32::from(options.lossless);
    config.method = options.compression.unwrap_or(4) as i32;
    config.alpha_quality = options.alpha_quality.unwrap_or(100) as i32;
    let encoded = encoder
        .encode_advanced(&config)
        .map_err(|error| anyhow::anyhow!("Encode WebP: {error:?}"))?;
    if let Some(profile) = profile {
        let alpha = rgba.pixels().any(|pixel| pixel.0[3] < 255);
        fs::write(
            target,
            webp_icc(&encoded, profile, image.dimensions(), alpha),
        )?;
    } else {
        fs::write(target, &*encoded)?;
    }
    Ok(())
}

fn write_pdf(target: &Path, image: &DynamicImage, options: &Options) -> Result<()> {
    use krilla::{Document, geom::Size, image::Image, page::PageSettings};
    let jpeg = jpeg_bytes(image, options, None)?;
    let image_data =
        Image::from_jpeg(jpeg.into(), true).map_err(|message| anyhow::anyhow!("{message}"))?;
    let scale = 72. / options.dpi as f32;
    let (width, height) = (image.width() as f32 * scale, image.height() as f32 * scale);
    let mut document = Document::new();
    let mut page = document
        .start_page_with(PageSettings::from_wh(width, height).context("Invalid image page size")?);
    let mut surface = page.surface();
    surface.draw_image(
        image_data,
        Size::from_wh(width, height).context("Invalid image size")?,
    );
    surface.finish();
    page.finish();
    fs::write(
        target,
        document
            .finish()
            .map_err(|error| anyhow::anyhow!("Write image PDF: {error:?}"))?,
    )?;
    Ok(())
}

fn write_image(
    target: &Path,
    image: &DynamicImage,
    format: &str,
    options: &Options,
    profile: Option<&[u8]>,
) -> Result<()> {
    match format {
        "png" => write_png(target, image, options.compression, profile)?,
        "jpg" => fs::write(target, jpeg_bytes(image, options, profile)?)?,
        "tiff" => write_tiff(target, image, options, profile)?,
        "webp" => write_webp(target, image, options, profile)?,
        "pdf" => write_pdf(target, image, options)?,
        "bmp" => {
            DynamicImage::ImageRgb8(flatten(image)).save_with_format(target, ImageFormat::Bmp)?
        }
        "ico" => {
            let dimension: u32 = options.icon_size.as_deref().unwrap_or("256").parse()?;
            image
                .thumbnail(dimension, dimension)
                .save_with_format(target, ImageFormat::Ico)?;
        }
        "gif" if options.gif_colors.is_none() => {
            image.save_with_format(target, ImageFormat::Gif)?
        }
        "heic" => crate::heif::encode(target, image, options.quality, profile)?,
        "gif" | "avif" => {
            let temporary = target
                .parent()
                .context("Missing stage folder")?
                .join("prepared.png");
            write_png(&temporary, image, None, profile)?;
            if format == "gif" {
                let graph = format!(
                    "split[a][b];[a]palettegen=max_colors={}[p];[b][p]paletteuse",
                    options.gif_colors.unwrap()
                );
                let mut cmd = command("ffmpeg")?;
                run_command(
                    cmd.args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostdin",
                        "-protocol_whitelist",
                        "file",
                        "-i",
                    ])
                    .arg(&temporary)
                    .args([
                        "-filter_complex_threads",
                        "1",
                        "-filter_complex",
                        &graph,
                        "-frames:v",
                        "1",
                        "-n",
                    ])
                    .arg(target),
                )?;
            } else {
                ffmpeg_image(&temporary, target, options)?;
            }
        }
        _ => bail!("Unsupported image format."),
    }
    Ok(())
}

pub(crate) fn convert_image(source: &Path, target: &Path, job: &Job) -> Result<Map<String, Value>> {
    let _slot = RASTER_SLOT
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let (image, profile) = decode(
        source,
        job,
        target.parent().context("Missing stage folder")?,
    )?;
    let options = &job.options;
    let image = if job.source_format == "svg" {
        image
    } else {
        resize(image, options.width, options.height)
    };
    write_image(target, &image, &job.target, options, profile.as_deref())?;
    Ok(json!({"width": image.width(), "height": image.height()})
        .as_object()
        .unwrap()
        .clone())
}

pub(crate) fn ranges(expression: &str, maximum: u32) -> Result<(String, u32)> {
    let expression: String = expression
        .chars()
        .filter(|value| !value.is_whitespace())
        .collect();
    ensure!(
        !expression.is_empty() && expression.len() <= 4096,
        "Enter pages such as 1,3-5."
    );
    let mut count = 0;
    for entry in expression.split(',') {
        let (first, last) = entry.split_once('-').unwrap_or((entry, entry));
        let parse = |number: &str| -> Result<u32> {
            ensure!(
                !number.starts_with('0')
                    && number.len() <= 6
                    && number.bytes().all(|byte| byte.is_ascii_digit()),
                "Enter pages such as 1,3-5."
            );
            Ok(number.parse()?)
        };
        let (first, last) = (parse(first)?, parse(last)?);
        ensure!(
            first > 0 && first <= last && last <= maximum,
            "Page selection must be within 1–{maximum}."
        );
        count += last - first + 1;
        ensure!(count <= 100000, "The selection exceeds 100,000 pages.");
    }
    Ok((expression, count))
}

fn version(selected: Option<&str>) -> Option<PdfDocumentVersion> {
    match selected {
        Some("1.4") => Some(PdfDocumentVersion::Pdf1_4),
        Some("1.5") => Some(PdfDocumentVersion::Pdf1_5),
        Some("1.6") => Some(PdfDocumentVersion::Pdf1_6),
        Some("1.7") => Some(PdfDocumentVersion::Pdf1_7),
        _ => None,
    }
}

pub(crate) fn convert_pdf(source: &Path, target: &Path, job: &Job) -> Result<Map<String, Value>> {
    let _slot = PDF_SLOT.lock().unwrap_or_else(|error| error.into_inner());
    let pdfium = pdfium()?;
    let mut document = pdfium.load_pdf_from_file(source, None)?;
    let count = u32::try_from(document.pages().len())?;
    let options = &job.options;
    let mut details = json!({"source_pages": count}).as_object().unwrap().clone();
    match job.target.as_str() {
        "pdf" => {
            if let Some(selection) = &options.pdf_pages {
                let (selection, expected) = ranges(selection, count)?;
                let mut output = pdfium.create_new_pdf()?;
                output
                    .pages_mut()
                    .copy_pages_from_document(&document, &selection, 0)?;
                ensure!(
                    u32::try_from(output.pages().len())? == expected,
                    "The PDF did not preserve the complete page selection."
                );
                if let Some(version) = version(options.pdf_version.as_deref()) {
                    output.set_version(version);
                }
                output.save_to_file(target)?;
                details.insert("output_pages".into(), expected.into());
            } else {
                if let Some(version) = version(options.pdf_version.as_deref()) {
                    document.set_version(version);
                }
                document.save_to_file(target)?;
                details.insert("output_pages".into(), count.into());
            }
        }
        "txt" => {
            let encoding = text::encoding(options.output_encoding.as_deref().unwrap_or("utf-8"))?;
            let mut output = BufWriter::new(File::create(target)?);
            output.write_all(encoding.bom(false))?;
            let mut seen = false;
            for (index, page) in document.pages().iter().enumerate() {
                let value = page.text()?.all().replace("\r\n", "\n");
                seen |= !value.trim().is_empty();
                if index > 0 {
                    output.write_all(&encoding.encode(&options.eol("\n").repeat(2))?)?;
                }
                output.write_all(&encoding.encode(&value.replace('\n', options.eol("\n")))?)?;
            }
            ensure!(
                seen,
                "The PDF has no selectable text. Run OCR before extracting text."
            );
            output.flush()?;
        }
        format => {
            ensure!(
                options.page <= count,
                "Page {} exceeds the source count of {count}.",
                options.page
            );
            let page = document.pages().get((options.page - 1).try_into()?)?;
            let image = resize(
                render_pdf_page(&page, options.dpi)?,
                options.width,
                options.height,
            );
            write_image(target, &image, format, options, None)?;
            details.insert("page".into(), options.page.into());
            details.insert("dpi".into(), options.dpi.into());
            details.insert("width".into(), image.width().into());
            details.insert("height".into(), image.height().into());
        }
    }
    Ok(details)
}

pub(crate) fn render_pdf_page(page: &PdfPage<'_>, dpi: u32) -> Result<DynamicImage> {
    let scale = dpi as f32 / 72.;
    check_dimensions(
        (page.width().value * scale).ceil() as u32,
        (page.height().value * scale).ceil() as u32,
    )?;
    let bitmap = page.render_with_config(&PdfRenderConfig::new().scale_page_by_factor(scale))?;
    Ok(bitmap.as_image()?)
}

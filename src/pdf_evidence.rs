use crate::image_file::{PDF_SLOT, pdfium, ranges, render_pdf_page};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Seek, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize)]
pub struct Receipt {
    schema_version: u32,
    source: PathBuf,
    source_bytes: u64,
    source_sha256: String,
    page_count: u32,
    dpi: u32,
    pages: Vec<Page>,
}

#[derive(Serialize)]
struct Page {
    page: u32,
    pdf_label: Option<String>,
    image: String,
    text: String,
    text_status: &'static str,
    width: u32,
    height: u32,
}

fn digest(file: &mut File) -> Result<(u64, String)> {
    file.rewind()?;
    let mut sha256 = Sha256::new();
    let size = std::io::copy(file, &mut sha256)?;
    file.rewind()?;
    Ok((size, format!("{:x}", sha256.finalize())))
}

pub fn create(input: &Path, selection: &str, output: &Path, dpi: u32) -> Result<Receipt> {
    ensure!(
        (36..=600).contains(&dpi),
        "Enter a resolution from 36 to 600 DPI."
    );
    ensure!(input.is_file(), "Choose a PDF file.");
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(
        output
            .symlink_metadata()
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
        "Output directory already exists or is inaccessible: {}",
        output.display()
    );
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Keep the PDF stable while checking the content and rendering the selected pages.
        options.share_mode(1);
    }
    let mut file = options.open(input)?;
    let input = input.canonicalize()?;
    let (source_bytes, source_sha256) = digest(&mut file)?;
    let stage = tempfile::Builder::new()
        .prefix(".pdf-evidence-")
        .tempdir_in(parent)?;
    let _slot = PDF_SLOT.lock().unwrap_or_else(|error| error.into_inner());
    let document = pdfium()?
        .load_pdf_from_reader(&mut file, None)
        .context("Open source PDF")?;
    let page_count = u32::try_from(document.pages().len())?;
    let (selection, selected) = ranges(selection, page_count)?;
    ensure!(
        selected <= 40,
        "Select at most 40 pages per evidence receipt."
    );
    let mut seen = HashSet::new();
    let mut pages = Vec::new();
    let mut output_bytes = 0;
    for spec in selection.split(',') {
        let (first, last) = spec.split_once('-').unwrap_or((spec, spec));
        for number in first.parse::<u32>()?..=last.parse::<u32>()? {
            if !seen.insert(number) {
                continue;
            }
            let page = document.pages().get((number - 1).try_into()?)?;
            let pdf_label = page.label().map(str::to_owned);
            let extracted = page.text()?.all();
            let image =
                render_pdf_page(&page, dpi).with_context(|| format!("Render PDF page {number}"))?;
            let image_name = format!("page-{number:03}.png");
            let text_name = format!("page-{number:03}.txt");
            let image_path = stage.path().join(&image_name);
            image.save(&image_path)?;
            output_bytes += fs::metadata(image_path)?.len() + extracted.len() as u64;
            ensure!(
                output_bytes <= 256 * 1024 * 1024,
                "Evidence exceeds 256 MiB. Select fewer pages or lower the resolution."
            );
            fs::write(stage.path().join(&text_name), &extracted)?;
            pages.push(Page {
                page: number,
                pdf_label,
                image: image_name,
                text: text_name,
                text_status: if extracted.trim().is_empty() {
                    "no_selectable_text"
                } else {
                    "extracted"
                },
                width: image.width(),
                height: image.height(),
            });
        }
    }
    drop(document);
    drop(_slot);
    ensure!(
        digest(&mut file)? == (source_bytes, source_sha256.clone()),
        "Source PDF changed during evidence extraction."
    );
    let receipt = Receipt {
        schema_version: 1,
        source: input,
        source_bytes,
        source_sha256,
        page_count,
        dpi,
        pages,
    };
    let mut manifest = File::create(stage.path().join("evidence.json"))?;
    serde_json::to_writer_pretty(&mut manifest, &receipt)?;
    writeln!(manifest)?;
    drop(manifest);

    let mut index = format!(
        "# PDF evidence\n\nSource: `{}`\n\nSHA-256: `{}`\n\n",
        receipt
            .source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy(),
        receipt.source_sha256
    );
    for page in &receipt.pages {
        index.push_str(&format!(
            "- PDF page {} of {} · [Page image]({}) · [Extracted text]({}){}\n",
            page.page,
            receipt.page_count,
            page.image,
            page.text,
            if page.text_status == "no_selectable_text" {
                " (no selectable text)"
            } else {
                ""
            }
        ));
    }
    index.push_str("\nThe PNGs preserve the page layout. Use them to check columns, tables, footnotes, and other visual relationships in the extracted text. Page numbers are one-based PDF positions. See [evidence.json](evidence.json) for page labels and source provenance.\n");
    fs::write(stage.path().join("README.md"), index)?;

    // Reserve the new destination without clobbering a competing writer. Publish the receipt last.
    fs::create_dir(output)?;
    let publish = |name: &str| fs::rename(stage.path().join(name), output.join(name));
    for page in &receipt.pages {
        publish(&page.image)?;
        publish(&page.text)?;
    }
    publish("README.md")?;
    publish("evidence.json")?;
    Ok(receipt)
}

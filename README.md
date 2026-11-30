# File Convert

<img src="icon.svg" width="56" alt="File Convert icon">

File Convert converts local files in mixed batches. Add files, choose a destination and output format, and inspect the outcome for each file. The Rust desktop and command line use the same conversion engine.

## Rust desktop and command line

![A three-file queue with its output format and destination in the inspector](docs/screenshots/rust-queue.png)

![A completed batch with a failed file selected and a one-file retry available](docs/screenshots/rust-results.png)

On Windows, open **File Convert** from the Desktop or Start menu, or open **File Convert.lnk** in the project folder. Each shortcut opens the installed app directly.

For a new checkout or an update from source, install Rust with rustup and run desktop setup once:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\install-desktop.ps1
```

From a developer terminal on any supported system, run `cargo run --locked --release` or use `cargo run --locked --release -- --help` for the JSON command-line entry points.

For headless work, add `--no-default-features` before `--` to skip desktop dependencies.

```text
cargo run --locked --release -- formats --from mp4
cargo run --locked --release -- plan sample.mov --to mp4 --output-dir exports
cargo run --locked --release -- convert sample.mov --to mp4 --output-dir exports
```

The Rust implementation supports exact copies and the listed image, audio, and video routes. FFmpeg must be available on PATH for encoding. Copies keep the original extension and bytes. The Rust command refuses output collisions and publishes only completed files. The queue paints before probing any conversion engines, virtualizes rows, and dispatches conversions off the UI thread. Select a row to see its details without changing the queue's position. A retry processes the remaining files. Changing the format or destination prepares a new batch.

## Additional conversion formats

The Windows compatibility CLI covers advanced document, PDF, spreadsheet, mixed manifest, and media options while those routes are being ported to Rust.

On 64-bit Windows, install Python 3.12 and run **Setup.cmd** for these CLI routes. It installs the pinned tools, including Pandoc, into the ignored .venv directory. FFmpeg and FFprobe on PATH provide audio and video conversions.

## Command line

```powershell
$convert = '.\bin\file-convert.cmd'
& $convert formats --from mp4 --search mp4 --print-json
& $convert convert 'C:/Inputs/Folder' --to same --recursive --print-json
& $convert convert 'C:/Inputs/Folder' --to same --recursive --copy --print-json
& $convert convert 'C:/Inputs/Report.pdf' --to same --pdf-pages '2,4-6' --pdf-version 1.7
& $convert convert 'C:/Inputs/Clip.mp4' --to mp4 --print-json
& $convert convert 'C:/Inputs/Clip.mp4' --to mp4 --recover --output-dir 'C:/Exports' --print-json
& $convert convert 'C:/Inputs/Clip.mp4' --to mp4 --width 1280 --fps 30 --audio-codec aac --audio-bitrate 192
& $convert plan 'C:/Inputs/Photo.png' 'C:/Inputs/Sketch.tiff' --to webp --output-dir 'C:/Exports' --print-json
& $convert convert 'C:/Inputs/Photo.png' 'C:/Inputs/Sketch.tiff' --to webp --output-dir 'C:/Exports' --print-json
& $convert convert 'C:/Inputs/Report.pdf' --to png --page 3 --dpi 180 -o 'C:/Exports/Page 3.png'
& $convert convert 'C:/Inputs/Inventory.xlsx' --to jsonl --sheet 'Stock' --print-json
& $convert convert 'C:/Inputs/Photos' --recursive --to jpg --output-dir 'C:/Exports'
```

`formats` resolves aliases such as `.jpeg` and `.yml`. Automatic names use the canonical extension. Use `-o` to specify a single exact name with a compatible extension. `plan` checks routes, engine availability and output paths without creating files or folders. Decoding happens during conversion. Folder scans skip generated `Converted` and staging folders while recursing. `--to same` includes every file in the scan, and an explicit unknown target extension includes files with that extension. When working with a custom output directory, put it outside the recursive input tree.

When a source format is specified, `formats --from EXT --print-json` lists the available flags and choices for each route under `options`. Codec choices follow container compatibility and installed FFmpeg encoders.

| Output | Representative settings |
| --- | --- |
| Video | Codec, quality or target bit rate, preset, size, frame rate, keyframe interval, damaged-packet recovery, supported metadata, and MP4/MOV layout |
| Audio | Codec, bit rate, sample rate, mono or stereo, and FLAC compression level |
| Images | Size, page or frame, color profile, compression and quality, JPEG progressive and subsampling settings, WebP lossless and transparency quality, GIF palette and repeat count, and ICO size where applicable |
| PDF | Page selection or PDF version for an existing file, page and DPI for image export, and paper size, orientation, font size, and margins for text PDF output |
| Documents, EPUB, and source text | Title, HTML fragment, contents depth, EPUB heading split level, wrap width, encodings, and line endings where supported |
| Data and workbooks | Input and output delimiter, encodings, BOM and line endings, worksheet selection and output name, JSON indentation or compact form, and YAML indentation or flow style |

Dimensions preserve aspect ratio. Two dimensions define the available size, and a single dimension sets that side subject to the 8,192-pixel limit on the other side. Video encoders may round to even dimensions. The default preserves the source frame rate for video and uses 15 fps for animated GIF output. Choose `--audio-codec none` on supported video formats for a silent export. Audio bitrate applies to lossy encoders.

Same-format media jobs perform a fresh encode. Recovery can export only the parts FFmpeg can read, and an MP4 without readable container information may fail. Completed exports report codec, size, frame rate, and audio details as applicable.

Use `--stdin --from EXT --to EXT` for up to 16 MiB of content. `--name` sets the output basename. Use UTF-8 input unless `--encoding` specifies another codec. On Windows PowerShell, set `$OutputEncoding = [Text.UTF8Encoding]::new($false)` before piping strings with non-ASCII characters.

### Mixed batches for AI and scripts

Pass `--manifest FILE` to `plan` or `convert`. The manifest has a numeric version and an array of items. Each item requires `input` and `to`. Optional keys include `from`, `output` and the route's settings. Use underscore names such as `audio_codec` for settings in JSON. Relative paths resolve from the manifest's folder. Repeating an input with different options is supported. A shared `--output-dir` applies to items without `output`.

```json
{
  "version": 1,
  "items": [
    {"input": "clip.mp4", "to": "mp4", "recover": true},
    {"input": "photo.png", "to": "webp", "width": 1200, "lossless": true},
    {"input": "inventory.xlsx", "to": "jsonl", "sheet": "Stock"},
    {"input": "report.pdf", "to": "png", "page": 2, "output": "exports/report-p2.png"}
  ]
}
```

```powershell
& $convert plan --manifest batch.json --print-json
& $convert convert --manifest batch.json --print-json
```

`--print-json` prints one UTF-8 JSON object with `schema_version`, `command`, `ok`, `exit_code` and operation data. Batch `results` have input, format pair, destination, engine, note, status, and `source_bytes` when readable. Byte-copy plans include `estimated_bytes` when the input size is known. Completed conversions include measured `bytes` and relevant media or page details. Exit 0 means all jobs succeeded or are ready. Exit 1 means a batch contains at least one blocked or failed item. Exit 2 means invalid arguments or an unreadable manifest. Ctrl+C requests cancellation and exits 130. Prior completed outputs are retained.

The default worker count is two. Set `--jobs 1` through `--jobs 8` to vary parallelism. One FFmpeg job runs at a time within a batch and encoder threads are bounded. Image and data jobs use their own limit. CSV, JSON Lines and XLSX writing use streaming where the output permits it. Successful outputs are staged beside the destination and published atomically. Existing inputs and outputs are preserved. When using automatic names, collisions receive a numbered suffix. An explicit output refuses collisions.

## Format coverage and tradeoffs

| Input family | Representative routes | Details |
| --- | --- | --- |
| Images | PNG, JPEG, WebP, AVIF, HEIC, TIFF, BMP, GIF and ICO to common raster formats or PDF. SVG to raster or PDF. | Select one page or frame. EXIF orientation is applied. JPEG, BMP and image PDF flatten transparency. SVG uses embedded artwork and rasterizes up to 2,048 pixels on the longest side. |
| Media | MP4, MOV, MKV, WebM, AVI, MPEG, WMV, MPEG transport stream, FLV, 3GP, and animated GIF. Audio outputs include MP3, WAV, FLAC, M4A, AAC, OGG, OPUS, AIFF, and WMA. | Uses the first applicable video and audio streams. Video can be re-encoded, and subtitles, extra tracks and chapters are omitted. GIF has no audio. |
| Documents | DOCX, ODT, RTF, Markdown, HTML, EPUB, TXT and notebook input to supported document targets. | Pandoc converts structure. Review styles, pagination and embedded media. Document-to-PDF exports selectable text with fresh pagination. Legacy binary DOC and DRM-protected ebooks are outside the current format graph. |
| PDF | PDF to PDF, TXT, PNG, JPEG, WebP, or TIFF. | PDF output can keep the original bytes, select pages, or rewrite the PDF version. Selecting pages creates a new document and may omit document-level features such as bookmarks. TXT extracts selectable text, and image export rasterizes the selected page. Scanned text needs OCR. |
| Data | CSV, TSV, JSON, JSON Lines, YAML, XLSX and ODS. XLS and XLSB are accepted as workbook input. | Table conversion requires named columns or consistent, scalar object records. Workbook exports take values from one sheet. Choose a sheet for multisheet files. XLSX exports type leading-equals strings as literal text. |
| Source | Common extensions such as Python, JS, TS, CSS, PowerShell, SQL, C, Rust and TOML to TXT, HTML or PDF. | Displays literal source with UTF-8 by default. No language translation or code execution. |

Find the exact live list with `file-convert formats --print-json`. The CLI uses `FILE_CONVERT_FFMPEG`, `FILE_CONVERT_FFPROBE` and `FILE_CONVERT_PANDOC` when set. Pandoc runs with its reader/writer sandbox and no external filters. Referenced external media can be omitted. XLSX reads values cached in the source by the spreadsheet application. Table exports do not carry formulas, styles, or worksheets beyond the one selected. The source file remains available for those details.

Engine references include [FFmpeg](https://ffmpeg.org/ffmpeg.html), [Pandoc](https://pandoc.org/MANUAL.html), [Pillow](https://pillow.readthedocs.io/), and [PDFium bindings](https://pypdfium2.readthedocs.io/).

## Maintenance

```powershell
.\.venv\Scripts\python.exe -m unittest discover -s tests -v
```

The Rust desktop uses the same planner and executor as the Rust CLI. The broader Windows CLI routes live in file_convert/. See [AGENTS.md](AGENTS.md) for verification and skill synchronization.

## License

[MIT](LICENSE).

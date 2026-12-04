---
name: file-convert
description: Convert local files and mixed batches, or create PDF evidence receipts with selected page images, verbatim selectable text, and source provenance. Supports media, documents, ebooks, spreadsheets, data, and source text.
---

# File Convert

On Windows, call the Rust CLI from the project checkout. `$convert = (Resolve-Path '.\bin\file-convert.cmd').Path`

```powershell
& $convert formats --from mp4 --search mp4 --print-json
& $convert convert 'C:/Inputs/Folder' --to same --recursive --print-json
& $convert convert 'C:/Inputs/report.pdf' --to same --pdf-pages '2,4-6' --print-json
& $convert pdf-evidence 'C:/Inputs/report.pdf' --pdf-pages '2,4-6' -o 'C:/Exports/Report evidence' --print-json
& $convert convert 'C:/Inputs/clip.mp4' --to mp4 --print-json
& $convert plan 'C:/Inputs/report.docx' --to epub --output-dir 'C:/Exports' --print-json
& $convert convert 'C:/Inputs/report.docx' --to epub --output-dir 'C:/Exports' --print-json
& $convert convert --manifest 'C:/Inputs/batch.json' --print-json
```

Use `formats --from EXT --print-json` to check the route and its `options` (types, choices, and ranges). Use the default H.264/AAC MP4 rebuild for ordinary same-format repair. Add `--recover` to skip packets FFmpeg identifies as damaged. Decoder warnings can accompany a usable result, and a file without readable streams or container information may fail. Where the route offers a quality setting, its default is 100 on the encoder’s quality scale. Use `plan` for destinations and compatibility, then read every `results[]` status and output from `convert`. Results include `source_bytes` when readable. Copy plans include the exact projected size in `estimated_bytes` when available. Completed jobs return measured `bytes`. Exit 1 allows mixed success and failure. Existing files are preserved. An explicit `-o FILE` refuses collisions. A directory or implicit destination adds numbered suffixes.

Use `pdf-evidence` for exact source references to PDF tables, footnotes, and quotations. The new folder holds the original PDF positions, source SHA-256, page PNGs, and verbatim text. Use PNGs to verify the layout and read image-only pages, which are flagged in the receipt.

Use `--to same` to preserve each input extension, including extensionless and unknown files. Copies are byte-for-byte where a writer is unavailable or copying is the safe default. Use `--copy` to force an exact copy of any same-format source. For mixed targets, or several pages or worksheets of one input, use a version 1 JSON manifest. Relative paths are relative to the manifest. Use underscore names for options such as `audio_codec` in the manifest. Read the repository `README.md` for keys and engine limits. Worksheet exports are value-only, PDF-to-image selects a page, image output selects a frame, and document-to-PDF uses text with fresh pagination. PDF-to-text requires selectable text. Never relabel an unsupported format as a conversion.

Keep user-requested exports in their requested destination and disposable checks under an ignored local review directory. Use `doctor --print-json` for missing engines. Use Video Tools for timelines, edits, trimming, captions, and compositing. On Windows, open **File Convert** from Desktop or Start, or use the project's **File Convert.lnk**. The shortcut opens the GUI directly. Run install-desktop.ps1 only for initial Windows setup or an update from source. On other supported systems, use cargo run --locked --release from the checkout. The desktop accepts file drops and shows output settings and selected-file results in a fixed inspector. Use the file-specific settings in the desktop inspector or the same conversion routes through the CLI. Run doctor --print-json to check native engines. On macOS and Linux, use the built Rust binary or prefix the CLI examples with cargo run --locked --release --no-default-features --bin file-convert --.

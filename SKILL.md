---
name: file-convert
description: Convert local files and mixed batches on Windows. Use for image, video, audio, document, ebook, PDF, spreadsheet, structured-data, or source-text format conversions, including directory batches and clipboard or stdin content.
---

# File Convert

From the project checkout, resolve the installed CLI before running it. `$convert = (Resolve-Path '.\bin\file-convert.cmd').Path`

```powershell
& $convert formats --from mp4 --search mp4 --print-json
& $convert convert 'C:/Inputs/Folder' --to same --recursive --print-json
& $convert convert 'C:/Inputs/report.pdf' --to same --pdf-pages '2,4-6' --print-json
& $convert convert 'C:/Inputs/clip.mp4' --to mp4 --print-json
& $convert plan 'C:/Inputs/report.docx' --to epub --output-dir 'C:/Exports' --print-json
& $convert convert 'C:/Inputs/report.docx' --to epub --output-dir 'C:/Exports' --print-json
& $convert convert --manifest 'C:/Inputs/batch.json' --print-json
```

Use `formats --from EXT --print-json` to check the route and its `options` (types, choices, and ranges). Use the default H.264/AAC MP4 rebuild for ordinary same-format repair. Add `--recover` to skip packets FFmpeg identifies as damaged. Decoder warnings can accompany a usable result, and a file without readable streams or container information may fail. Where the route offers a quality setting, its default is 100 on the encoder’s quality scale. Use `plan` for destinations and compatibility, then read every `results[]` status and output from `convert`. Results include `source_bytes` when readable. Copy plans include the exact projected size in `estimated_bytes` when available. Completed jobs return measured `bytes`. Exit 1 allows mixed success and failure. Existing files are preserved. An explicit `-o FILE` refuses collisions. A directory or implicit destination adds numbered suffixes.

Use `--to same` to preserve each input extension, including extensionless and unknown files. Copies are byte-for-byte where a writer is unavailable or copying is the safe default. Use `--copy` to force an exact copy of any same-format source. For mixed targets, or several pages or worksheets of one input, use a version 1 JSON manifest. Relative paths are relative to the manifest. Use underscore names for options such as `audio_codec` in the manifest. Read the repository `README.md` for keys and engine limits. Worksheet exports are value-only, PDF-to-image selects a page, image output selects a frame, and document-to-PDF uses text with fresh pagination. PDF-to-text requires selectable text. Never relabel an unsupported format as a conversion.

Keep user-requested exports in their requested destination and disposable checks under an ignored local review directory. Use `doctor --print-json` for missing engines. Use Video Tools for timelines, edits, trimming, captions, and compositing. Use the File Convert executable or `Open File Convert.cmd` for human review. Use **Browse files** in the empty queue. Select a row and press Enter to inspect it in **Details**. The GUI shows original and converted sizes. A leading `≈` denotes a bit rate estimate. Pick an output format to open its options before assigning it. Search or filter categories to see why a target is unavailable.

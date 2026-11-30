# File Convert maintenance

The portable implementation is Rust under `src/`. Run the desktop with `cargo run --locked --release`. Use the same Rust engine for CLI and desktop routes. Keep batch I/O off the event thread and support exact-copy and no-clobber semantics. Existing Python features below are the parity reference while they are being ported. Release packaging is optional. Never claim format or platform parity without fixtures.

The Rust desktop keeps a stable output inspector alongside the virtualized queue. `--render-review PATH queue`, `empty`, `results`, or `compact` captures the native renderer with fictional inputs. Keep `icon.svg`, `icon.ico`, `src/app-icon.png`, and `wordmark.png` consistent. Show both a queued batch and its results in the README when changing this interface.

File Convert is a Windows batch converter for local files, with an AI-oriented CLI and a separately packaged GUI. Keep both entry points on the directed registry in `file_convert/formats.py` and the same planner and executor in `file_convert/core.py`. Reuse the engine modules for new routes. The desktop theme, view marker motion, and DPI setup live in `file_convert/desktop.py`. The queue uses `file_convert/sizes.py` for display units and bitrate estimates. Probe media off the GUI thread and distinguish estimated bytes from completed output sizes.

- Preserve existing source and destination files. Publish only a completed staged output. An individual failure must leave the remaining jobs runnable and report the failed input.
- Define format-specific settings in `file_convert/options.py` so the GUI, CLI, and manifest share one contract. Keep same-format output on the usual staged publication path. MP4 defaults to H.264/AAC with timestamp generation where possible and recovery is opt-in. The Same target preserves the actual suffix. Use exact copying for files without a writer and as the default for structured documents where rewriting could drop information. Reject format-specific changes on an exact byte copy.
- Register a route only when its input/output semantics are defined. State likely losses on the route and use the optional warning for consequential changes. The picker defaults to usable targets. Search and category filters may reveal unavailable choices for explanation. Settings can be opened from a highlighted target before assigning it. `formats` and the picker must use the registry.
- Keep `--print-json` schema 1 compatible and use explicit versioning for incompatible changes. Add an example manifest or CLI case in the README when its contract changes.
- Keep temporary QA data and source originals out of Git. Use a local ignored directory for generated QA assets and captures. Repo screenshots show a real running app with synthetic data.
- The empty queue's double-click uses the same file picker as Ctrl+O. A populated row's double-click opens its options or result details.
- Rebuild with `Build App.cmd` after UI or engine changes. Keep the project icon in `icon.svg`, the multiresolution `icon.ico`, and the header art in `wordmark.png` visually consistent. Verify the live window icon, executable resources, and 16 px legibility when changing branding.
- Update `skills/file-convert/SKILL.md` and its matching installed copy in the local Codex skills directory together. When Screen Tools shares this checkout's tool catalog, run its local catalog check.

## Public source

Treat tracked material as public. Keep private inputs, clipboard content, manifests with personal paths,
settings, conversion outputs, and credentials under ignored local storage or outside the checkout.
Use fictional inputs and portable paths in documentation, tests, and screenshots. Review tracked
changes before pushing.

## Queue behavior

Formats and Details share a reserved panel so switching views keeps the queue, selection, and scroll intact.
A 150 ms view marker follows selection and respects the Windows animation setting. Refresh the format list
only when source format and suffix, search, or category have changed. Option capabilities are derived
once per distinct source kind. Keep progress delivery bounded per UI turn and repaint controls once per
slice. Maintain every worker result and never derive conversion decisions from a partial GUI update.

## Verification

Windows x64 with Python 3.12, FFmpeg 8.0.1 and bundled Pandoc 3.9. The initial synthetic sweep verified 77 conversions across all 37 output types, then checked source hashes, worksheet data and literal strings, container codecs, EPUB packaging, PDF text, and image dimensions/pixels. The GUI batch review includes eight different outputs, format search, clipboard files/images/text, the option dialog and a resized window. The 1.1 checks cover an interrupted MP4, default and tuned MP4 encodes, same-format PNG compression, structured exports, and the contextual settings dialog. The 1.2 checks cover unknown and extensionless files, PDF page selection and version, exact workbook copies, source text settings, and expanded media and document controls. The 1.3 checks cover opening JPEG and CSV settings directly from the picker and showing route warnings. The 1.4 checks cover the two size columns, exact copy and bit rate estimates, measured output bytes, the quality default of 100, and the Windows controls at 125% display scaling. The regression suite covers the shared contract, option validation, and bounded delivery of desktop worker reports.

Run `Setup.cmd` for a new checkout, `bin/file-convert.cmd doctor --print-json` for capability diagnosis, `Open File Convert.cmd` for the native app, and `.venv/Scripts/python.exe -m unittest discover -s tests -v` for regression tests. The build artifacts are local to each checkout.

Known boundaries include OCR for scanned PDFs, faithful Office layout in PDF, whole-animation image transcodes and legacy binary DOC. The current graph exposes text PDF, explicit frame selection and structure-based document conversions where appropriate.

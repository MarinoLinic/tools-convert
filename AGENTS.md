# File Convert maintenance

The native File Convert interface is implemented in Rust in src/. Windows shortcuts target the installed file-convert-desktop executable. Run install-desktop.ps1 explicitly to build and refresh the installation. The desktop executable uses the Windows GUI subsystem and the command-line binary keeps console and JSON output. Never run Cargo, Python setup, or a shell wrapper from a daily app shortcut.

The Rust desktop keeps a stable output inspector alongside the virtualized queue. The review command accepts queue, empty, results, or compact and captures the native renderer with fictional inputs. Keep icon.svg, icon.ico, and src/app-icon.png consistent. Verify the native icon and the Windows executable resource after branding changes. Refresh the queue and results screenshots after material interface changes.

- Share the Rust planner and executor between desktop and command line. Keep batch I/O off the event thread, use bounded worker delivery, and preserve source files, exact-copy semantics, and existing destinations. Publish only a completed staged output.
- The Windows compatibility CLI under file_convert/ retains additional document, PDF, spreadsheet, media, and mixed-manifest routes. Use the directed registry in file_convert/formats.py and the shared planner and executor in file_convert/core.py. Keep --print-json schema 1 compatible and version incompatible changes.
- Define format-specific options once. Keep defaults, losses, and supported arguments visible in formats output. Keep the same-format action consistent with the selected route and preserve the actual suffix on exact copies.
- Preserve non-ASCII filenames. Plan and convert through the same engine and check output contents with focused fixtures.
- Treat all pushes as public. Keep private inputs, clipboard data, manifests with personal paths, settings, outputs, and credentials under ignored local storage or outside the checkout. Use fictional fixture paths and screenshots.
- Keep SKILL.md, skills/file-convert/SKILL.md, and the matching installed skill in sync. Run the shared tool catalog check when altering its entry.
- Verify changes with cargo check --locked --all-targets and cargo test --locked --no-default-features. Use .venv/Scripts/python.exe -m unittest discover -s tests -v for compatibility CLI changes. Capture the native renderer with cargo run --locked --release -- --render-review OUTPUT.png queue.

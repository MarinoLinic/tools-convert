use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

fn cli(root: &Path, args: &[&str]) -> (Output, Value) {
    let run = Command::new(env!("CARGO_BIN_EXE_file-convert"))
        .current_dir(root)
        .arg("--print-json")
        .args(args)
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&run.stdout).unwrap_or_else(|error| {
        panic!(
            "{error}; stdout={:?}; stderr={:?}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        )
    });
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["exit_code"], run.status.code().unwrap());
    (run, report)
}

fn text_file(root: &Path, name: &str, data: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data.as_bytes()).unwrap();
}

#[test]
fn batch_manifest_keeps_relative_outputs_and_partial_success() {
    let root = TempDir::new().unwrap();
    text_file(
        root.path(),
        "Ždral.csv",
        "name,note\nŽdral,\"south, near dock\"\n",
    );
    text_file(
        root.path(),
        "batch.json",
        r#"{"version":1,"items":[{"input":"Ždral.csv","to":"json","compact":true,"output":"report.json"},{"input":"Ždral.csv","to":"mp4"}]}"#,
    );
    let (status, report) = cli(root.path(), &["plan", "--manifest", "batch.json"]);
    assert!(!status.status.success());
    assert_eq!(report["results"][0]["status"], "ready");
    assert_eq!(report["results"][1]["status"], "blocked");
    assert!(!root.path().join("report.json").exists());

    let (_, report) = cli(root.path(), &["convert", "--manifest", "batch.json"]);
    assert_eq!(report["results"][0]["status"], "converted");
    assert_eq!(report["results"][1]["status"], "blocked");
    assert_eq!(
        fs::read_to_string(root.path().join("report.json")).unwrap(),
        "[{\"name\":\"Ždral\",\"note\":\"south, near dock\"}]\n"
    );
    assert!(
        fs::read_to_string(root.path().join("Ždral.csv"))
            .unwrap()
            .contains("south, near dock")
    );
}

#[test]
fn automatic_names_skip_existing_outputs_and_same_extension_variants() {
    let root = TempDir::new().unwrap();
    text_file(root.path(), "a/example.txt", "first");
    text_file(root.path(), "b/example.txt", "second");
    text_file(root.path(), "publishing/example.txt", "existing");
    text_file(root.path(), "a/converted/ignore.csv", "name\nskip\n");
    text_file(
        root.path(),
        ".file-convert-hidden/not-an-input.txt",
        "ignore",
    );
    let (_, report) = cli(
        root.path(),
        &[
            "convert",
            "a",
            "b",
            "--recursive",
            "--to",
            "same",
            "--output-dir",
            "publishing",
        ],
    );
    let items = report["results"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["status"], "converted");
    assert_eq!(items[1]["status"], "converted");
    for (file, text) in [
        ("example.txt", "existing"),
        ("example (2).txt", "first"),
        ("example (3).txt", "second"),
    ] {
        assert_eq!(
            fs::read_to_string(root.path().join("publishing").join(file)).unwrap(),
            text
        );
    }
    let (_, report) = cli(
        root.path(),
        &[
            "convert",
            "a/example.txt",
            "--to",
            "same",
            "-o",
            "a/example.txt",
        ],
    );
    assert!(
        report["results"][0]["error"]
            .as_str()
            .unwrap()
            .contains("replace a batch input")
    );
}

#[test]
fn structured_failure_publishes_no_file_and_handles_formula_like_text() {
    use calamine::{Data, Reader};
    let root = TempDir::new().unwrap();
    text_file(
        root.path(),
        "bad.jsonl",
        "{\"label\":\"ok\"}\n{\"label\":\"x\",\"label\":\"y\"}\n",
    );
    let (_, report) = cli(
        root.path(),
        &["convert", "bad.jsonl", "--to", "xlsx", "-o", "failed.xlsx"],
    );
    assert_eq!(report["results"][0]["status"], "failed");
    assert!(
        report["results"][0]["error"]
            .as_str()
            .unwrap()
            .contains("Duplicate key")
    );
    assert!(!root.path().join("failed.xlsx").exists());
    assert!(!root.path().read_dir().unwrap().any(|item| {
        item.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".file-convert-")
    }));

    text_file(root.path(), "test.csv", "name,val\n=1+2,12\n");
    let (_, report) = cli(
        root.path(),
        &[
            "convert",
            "test.csv",
            "--to",
            "xlsx",
            "--sheet-name",
            "Stock",
            "-o",
            "book.xlsx",
        ],
    );
    assert_eq!(report["results"][0]["status"], "converted");
    let mut book: calamine::Xlsx<_> =
        calamine::open_workbook(root.path().join("book.xlsx")).unwrap();
    assert_eq!(book.sheet_names(), &["Stock"]);
    let data = book.worksheet_range("Stock").unwrap();
    assert_eq!(data[(1, 0)], Data::String("=1+2".into()));
    let (_, report) = cli(
        root.path(),
        &[
            "convert",
            "book.xlsx",
            "--to",
            "jsonl",
            "--sheet",
            "Stock",
            "-o",
            "dump.jsonl",
        ],
    );
    assert_eq!(report["results"][0]["status"], "converted");
    assert_eq!(
        fs::read_to_string(root.path().join("dump.jsonl")).unwrap(),
        "{\"name\":\"=1+2\",\"val\":\"12\"}\n"
    );
}

#[test]
fn same_preserves_nonstandard_extensions_and_text_overrides() {
    let root = TempDir::new().unwrap();
    text_file(root.path(), "logic.TS", "export const token = 7;\r\n");
    text_file(root.path(), "cover.apng", "sample APNG copy");
    text_file(root.path(), "example", "plain extensionless");
    text_file(root.path(), "report.đ print", "unusual extension");
    let (_, report) = cli(
        root.path(),
        &[
            "convert",
            "logic.TS",
            "cover.apng",
            "example",
            "report.đ print",
            "--to",
            "same",
            "--copy",
        ],
    );
    assert!(
        report["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|result| result["status"] == "converted" && result["engine"] == "copy")
    );
    assert_eq!(
        fs::read_to_string(root.path().join("Converted/logic.TS")).unwrap(),
        "export const token = 7;\r\n"
    );
    let (_, report) = cli(
        root.path(),
        &[
            "convert",
            "logic.TS",
            "--to",
            "same",
            "--line-ending",
            "lf",
            "-o",
            "other.TS",
        ],
    );
    assert_eq!(report["results"][0]["status"], "converted");
    assert_eq!(
        fs::read_to_string(root.path().join("other.TS")).unwrap(),
        "export const token = 7;\n"
    );
}

#[test]
fn raster_formats_keep_correct_size_and_flatten_transparency_when_needed() {
    let root = TempDir::new().unwrap();
    let image = image::RgbaImage::from_pixel(80, 40, image::Rgba([255, 0, 0, 0]));
    image.save(root.path().join("source.png")).unwrap();
    let (_, report) = cli(
        root.path(),
        &[
            "convert",
            "source.png",
            "--to",
            "jpg",
            "--width",
            "40",
            "-o",
            "new.jpg",
        ],
    );
    assert_eq!(report["results"][0]["status"], "converted");
    let output = image::open(root.path().join("new.jpg")).unwrap().to_rgb8();
    assert_eq!(output.dimensions(), (40, 20));
    assert_eq!(output.get_pixel(0, 0).0, [255, 255, 255]);
}

#[test]
fn pdf_document_text_and_page_operations_use_native_engines() {
    let root = TempDir::new().unwrap();
    let (_, doctor) = cli(root.path(), &["doctor"]);
    if doctor["engines"]["pdfium"] != true {
        return;
    }
    let content: String = (1..110)
        .map(|i| format!("Ždral, sample line {i}\n"))
        .collect();
    text_file(root.path(), "story.txt", &content);
    let (_, made) = cli(
        root.path(),
        &["convert", "story.txt", "--to", "pdf", "-o", "story.pdf"],
    );
    assert_eq!(made["results"][0]["status"], "converted", "{made}");
    let (_, excerpt) = cli(
        root.path(),
        &[
            "convert",
            "story.pdf",
            "--to",
            "same",
            "--pdf-pages",
            "2",
            "--pdf-version",
            "1.5",
            "-o",
            "excerpt.pdf",
        ],
    );
    assert_eq!(excerpt["results"][0]["status"], "converted", "{excerpt}");
    assert_eq!(excerpt["results"][0]["output_pages"], 1);
    assert!(
        fs::read(root.path().join("excerpt.pdf"))
            .unwrap()
            .starts_with(b"%PDF-1.5")
    );
    let (_, read) = cli(
        root.path(),
        &["convert", "excerpt.pdf", "--to", "txt", "-o", "excerpt.txt"],
    );
    assert_eq!(read["results"][0]["status"], "converted", "{read}");
    assert!(
        fs::read_to_string(root.path().join("excerpt.txt"))
            .unwrap()
            .contains("Ždral")
    );
    let (_, receipt) = cli(
        root.path(),
        &[
            "pdf-evidence",
            "story.pdf",
            "--pdf-pages",
            "2,1,2",
            "-o",
            "evidence",
        ],
    );
    assert_eq!(receipt["ok"], true, "{receipt}");
    assert_eq!(receipt["evidence"]["pages"][0]["page"], 2);
    assert_eq!(receipt["evidence"]["pages"][1]["page"], 1);
    assert_eq!(receipt["evidence"]["pages"].as_array().unwrap().len(), 2);
    assert_eq!(
        receipt["evidence"]["source_sha256"].as_str().unwrap().len(),
        64
    );
    assert!(root.path().join("evidence/evidence.json").is_file());
    assert!(
        fs::read(root.path().join("evidence/page-002.png"))
            .unwrap()
            .starts_with(b"\x89PNG")
    );
    let (_, failure) = cli(
        root.path(),
        &[
            "pdf-evidence",
            "story.pdf",
            "--pdf-pages",
            "2",
            "-o",
            "evidence",
        ],
    );
    assert_eq!(failure["ok"], false);
}

#[test]
fn concurrent_writers_publish_one_complete_destination() {
    let root = TempDir::new().unwrap();
    text_file(root.path(), "first.txt", &"first".repeat(512 * 1024));
    text_file(root.path(), "second.txt", &"second".repeat(512 * 1024));
    let statuses = std::thread::scope(|scope| {
        let handles = ["first.txt", "second.txt"].map(|input| {
            let path = root.path();
            scope.spawn(move || {
                cli(
                    path,
                    &["convert", input, "--to", "same", "-o", "target.txt"],
                )
                .0
                .status
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    assert_eq!(statuses.iter().filter(|status| status.success()).count(), 1);
    let published = fs::read(root.path().join("target.txt")).unwrap();
    assert!(
        ["first.txt", "second.txt"]
            .iter()
            .any(|input| { fs::read(root.path().join(input)).unwrap() == published })
    );
    assert!(!root.path().read_dir().unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".file-convert-")
    }));
}

#[test]
fn inline_input_uses_explicit_encodings_and_safe_names() {
    use std::io::Write;
    use std::process::Stdio;
    let root = TempDir::new().unwrap();
    let mut process = Command::new(env!("CARGO_BIN_EXE_file-convert"))
        .current_dir(root.path())
        .args([
            "convert",
            "--stdin",
            "--from",
            "txt",
            "--to",
            "html",
            "--name",
            "café",
            "--encoding",
            "windows-1252",
            "--print-json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(b"caf\xe9 <notes>")
        .unwrap();
    let output = process.wait_with_output().unwrap();
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{result}");
    let saved = result["results"][0]["output"].as_str().unwrap();
    assert!(saved.ends_with("café.html"));
    assert!(
        fs::read_to_string(saved)
            .unwrap()
            .contains("café &lt;notes&gt;")
    );
}

#[test]
fn same_format_gif_retains_animation() {
    use image::{
        AnimationDecoder, Delay, Frame, Rgba, RgbaImage,
        codecs::gif::{GifDecoder, GifEncoder},
    };
    use std::io::BufReader;
    let root = TempDir::new().unwrap();
    let (_, doctor) = cli(root.path(), &["doctor"]);
    if doctor["engines"]["ffmpeg"].is_null() || doctor["engines"]["ffprobe"].is_null() {
        return;
    }
    let path = root.path().join("animated.gif");
    let mut gif = GifEncoder::new(fs::File::create(&path).unwrap());
    gif.encode_frames(
        [Rgba([245, 112, 48, 255]), Rgba([80, 141, 218, 255])].map(|color| {
            Frame::from_parts(
                RgbaImage::from_pixel(40, 24, color),
                0,
                0,
                Delay::from_numer_denom_ms(200, 1),
            )
        }),
    )
    .unwrap();
    drop(gif);
    let (_, report) = cli(
        root.path(),
        &["convert", "animated.gif", "--to", "same", "-o", "saved.gif"],
    );
    assert_eq!(report["results"][0]["status"], "converted", "{report}");
    assert_eq!(report["results"][0]["engine"], "media");
    let out = GifDecoder::new(BufReader::new(
        fs::File::open(root.path().join("saved.gif")).unwrap(),
    ))
    .unwrap();
    assert!(out.into_frames().collect_frames().unwrap().len() > 1);
}

#[test]
fn cli_discovers_source_text_formats() {
    let root = TempDir::new().unwrap();
    let (_, report) = cli(root.path(), &["formats", "--search=plain text"]);
    let text = &report["formats"][0];
    assert_eq!(text["extension"], "txt");
    let sources = text["available_from"].as_array().unwrap();
    assert!(sources.iter().any(|source| source == "rs"));
    assert!(sources.iter().any(|source| source == "ts-code"));
    let (_, report) = cli(
        root.path(),
        &["formats", "--from=ts-code", "--search=typescript"],
    );
    assert_eq!(report["formats"][0]["category"], "Source code");
    assert_eq!(report["formats"][0]["name"], "TypeScript source");
}

#[test]
fn long_values_accept_equals_without_changing_toggles_or_paths() {
    let root = TempDir::new().unwrap();
    text_file(root.path(), "source.txt", "safe text");
    let (_, report) = cli(
        root.path(),
        &[
            "plan",
            "source.txt",
            "--to=html",
            "--output=Čaj note.html",
            "--title=Title = example",
        ],
    );
    assert_eq!(report["results"][0]["status"], "ready");
    assert!(
        report["results"][0]["output"]
            .as_str()
            .unwrap()
            .ends_with("Čaj note.html")
    );
    assert!(!root.path().join("Čaj note.html").exists());
    let (run, _) = cli(
        root.path(),
        &["plan", "source.txt", "--to=same", "--copy=true"],
    );
    assert_eq!(run.status.code(), Some(2));
    text_file(root.path(), "--to=archive.txt", "positional path");
    let (_, report) = cli(
        root.path(),
        &["plan", "--to=same", "--", "--to=archive.txt"],
    );
    assert_eq!(report["results"][0]["status"], "ready");
}

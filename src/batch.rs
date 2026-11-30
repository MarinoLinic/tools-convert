use crate::{
    Engine, Input, Job, Options, Planner, Request, TARGETS, absolutize, data, execute_details,
    formats, normalize, options, path_key, registry, source_format, tool_path, unavailable,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

pub const MAX_INLINE_INPUT: usize = 16 * 1024 * 1024;

pub struct Planned {
    pub job: Option<Job>,
    report: Value,
}

impl Planned {
    pub fn report(&self) -> &Value {
        &self.report
    }
}

#[cfg(windows)]
fn directory_is_link(entry: &fs::DirEntry) -> io::Result<bool> {
    use std::os::windows::fs::MetadataExt;
    Ok(fs::symlink_metadata(entry.path())?.file_attributes() & 0x400 != 0)
}

#[cfg(not(windows))]
fn directory_is_link(entry: &fs::DirEntry) -> io::Result<bool> {
    Ok(entry.file_type()?.is_symlink())
}

pub fn scan(paths: &[PathBuf], recursive: bool, target: &str) -> Result<Vec<PathBuf>> {
    let target = normalize(target);
    let mut inputs = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |path: PathBuf| -> Result<()> {
        if seen.insert(path_key(&path)?) {
            inputs.push(path);
        }
        Ok(())
    };
    for path in paths {
        let path = absolutize(path)?;
        if !path.is_dir() {
            add(path)?;
            continue;
        }
        let mut directories = vec![path.clone()];
        let mut found = false;
        while let Some(dir) = directories.pop() {
            let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
            entries.sort_by_key(fs::DirEntry::file_name);
            let mut descend = Vec::new();
            for entry in entries {
                let entry_path = entry.path();
                if entry.file_type()?.is_dir() {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if recursive
                        && name != "converted"
                        && !name.starts_with(".file-convert-")
                        && !directory_is_link(&entry)?
                    {
                        descend.push(entry_path);
                    }
                } else if entry_path.is_file() {
                    let format = source_format(&entry_path);
                    if target == "same" || registry::known(&format) || format == target {
                        add(entry_path)?;
                        found = true;
                    }
                }
            }
            directories.extend(descend.into_iter().rev());
        }
        ensure!(found, "No matching files found in {}.", path.display());
    }
    Ok(inputs)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    items: Vec<ManifestItem>,
}

#[derive(Deserialize)]
struct ManifestItem {
    input: PathBuf,
    to: String,
    from: Option<String>,
    output: Option<PathBuf>,
    #[serde(flatten)]
    options: Map<String, Value>,
}

pub fn read_manifest(path: &Path, defaults: &Options) -> Result<Vec<Request>> {
    let path = absolutize(path)?;
    let base = path
        .parent()
        .context("The manifest has no containing folder.")?;
    let bytes = fs::read(&path).context("Read the conversion manifest")?;
    let manifest: Manifest = serde_json::from_value(data::parse_json(std::str::from_utf8(
        bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes),
    )?)?)
    .context("Invalid schema-version-1 manifest")?;
    ensure!(manifest.version == 1, "Conversion manifests use version 1.");
    ensure!(
        !manifest.items.is_empty(),
        "The manifest needs at least one item."
    );
    manifest
        .items
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            ensure!(
                !item.input.as_os_str().is_empty() && !item.to.trim().is_empty(),
                "Manifest item {} requires input and to.",
                index + 1
            );
            if let Some(from) = &item.from {
                ensure!(
                    !from.trim().is_empty(),
                    "Manifest input format cannot be blank."
                );
            }
            if let Some(output) = &item.output {
                ensure!(
                    !output.as_os_str().is_empty(),
                    "Manifest output cannot be blank."
                );
            }
            let mut options = serde_json::to_value(defaults)?
                .as_object()
                .cloned()
                .unwrap_or_default();
            options.extend(item.options);
            Ok(Request {
                source: Input::Path(absolutize(&base.join(item.input))?),
                target: item.to,
                options: serde_json::from_value(Value::Object(options))
                    .with_context(|| format!("Manifest item {} settings", index + 1))?,
                source_format: item.from,
                output: item.output.map(|path| base.join(path)),
            })
        })
        .collect()
}

pub fn stdin_request(
    target: String,
    source_format: String,
    name: &str,
    options: Options,
    output: Option<PathBuf>,
    reader: Option<&mut dyn Read>,
) -> Result<Request> {
    ensure!(
        crate::valid_format(&source_format) && !source_format.is_empty(),
        "--from must be a format name."
    );
    ensure!(
        !name.is_empty()
            && !name.ends_with(['.', ' '])
            && !name.contains(['/', '\\', '<', '>', ':', '"', '|', '?', '*', '\0']),
        "--name must be a valid filename without folder components."
    );
    let mut payload = Vec::new();
    if let Some(reader) = reader {
        reader
            .take((MAX_INLINE_INPUT + 1) as u64)
            .read_to_end(&mut payload)?;
        ensure!(
            payload.len() <= MAX_INLINE_INPUT,
            "--stdin exceeds 16 MiB. Save the input to a file."
        );
    }
    Ok(Request {
        source: Input::Bytes {
            name: format!("{name}.{source_format}").into(),
            payload: payload.into(),
            default_directory: None,
        },
        target,
        options,
        source_format: Some(source_format),
        output,
    })
}

pub fn plan(requests: Vec<Request>, directory: Option<&Path>) -> Result<Vec<Planned>> {
    let mut planner = Planner::new(&requests)?;
    requests.into_iter().map(|request| {
        let input = request.source.label();
        let size = request.source.size();
        let from = request.source_format.clone().unwrap_or_else(|| request.source.format());
        let target = if normalize(&request.target) == "same" { from.clone() } else { normalize(&request.target) };
        let output = request.output.clone();
        Ok(match planner.item(request, directory) {
            Ok(job) => {
                let report = job.report();
                Planned { job: Some(job), report }
            }
            Err(error) => Planned { job: None, report: json!({
                "input": input, "source_bytes": size, "from": from, "to": target,
                "output": output, "engine": null, "note": null, "status": "blocked", "error": format!("{error:#}")
            }) },
        })
    }).collect()
}

pub fn execute_one(plan: &Planned) -> Value {
    let mut report = plan.report.clone();
    if let Some(job) = &plan.job {
        match execute_details(job) {
            Ok(details) => {
                report["status"] = "converted".into();
                if let Some(values) = report.as_object_mut() {
                    values.extend(details);
                }
            }
            Err(error) => {
                report["status"] = if crate::cancel::requested() {
                    "cancelled"
                } else {
                    "failed"
                }
                .into();
                report["error"] = format!("{error:#}").into();
            }
        }
    }
    report
}

pub fn execute(plans: &[Planned], jobs: usize) -> Result<Vec<Value>> {
    ensure!((1..=8).contains(&jobs), "Jobs must be between 1 and 8.");
    let next = AtomicUsize::new(0);
    let results: Vec<_> = (0..plans.len()).map(|_| Mutex::new(Value::Null)).collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(plans.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(plan) = plans.get(index) else { break };
                    *results[index]
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = execute_one(plan);
                }
            });
        }
    });
    Ok(results
        .into_iter()
        .map(|result| {
            result
                .into_inner()
                .unwrap_or_else(|error| error.into_inner())
        })
        .collect())
}

pub fn describe_tools() -> Value {
    json!({
        "ffmpeg": tool_path("ffmpeg"),
        "ffprobe": tool_path("ffprobe"),
        "pandoc": tool_path("pandoc"),
        "pdfium": crate::image_file::pdfium_available(),
        "heif_decode": crate::heif::available(true, false),
        "heif_encode": crate::heif::available(false, true),
        "native_engines": ["copy", "data", "image", "text", "document-pdf"],
    })
}

pub fn describe_formats(source: Option<&str>, query: &str) -> Vec<Value> {
    let default = serde_json::to_value(Options::default()).expect("valid default settings");
    let source = source.map(normalize);
    let query = normalize(query);
    let mut targets: Vec<&str> = match &source {
        Some(source) => formats(source)
            .into_iter()
            .filter(|target| *target != "same")
            .collect(),
        None => TARGETS
            .iter()
            .copied()
            .filter(|target| *target != "same")
            .collect(),
    };
    if let Some(source) = &source
        && !source.is_empty()
        && !targets.iter().any(|target| *target == source)
    {
        targets.push(source);
    }
    targets.into_iter().filter_map(|target| {
        let format = registry::info(target);
        let preferred = format.map_or_else(|| match target {
            "ts-code" => "TypeScript source".into(),
            extension if registry::is_code(extension) => format!("{} source", extension.to_ascii_uppercase()),
            _ => format!(".{target} file"),
        }, |fmt| fmt.name.to_string());
        let category = format.map_or_else(|| if registry::is_code(target) { "Source code" } else { "Other" }, |fmt| fmt.category);
        let aliases = format.map_or(&[][..], |fmt| fmt.aliases);
        if !query.is_empty() && !(preferred.to_ascii_lowercase().contains(&query) || target.contains(&query)
            || category.to_ascii_lowercase().contains(&query) || aliases.iter().any(|alias| alias.contains(&query))) {
            return None;
        }
        let mut result = json!({ "extension": target, "name": preferred, "aliases": aliases, "category": category });
        if let Some(source) = &source {
            let mut engine = registry::route(source, target)?;
            let mut unavailable = unavailable(engine, source, target);
            if source == target && unavailable.is_some() {
                engine = Engine::Copy;
                unavailable = None;
            }
            let (note, warning) = registry::engine_description(engine, source, target);
            let mut fields = Map::new();
            for spec in options::settings(source, target, engine) {
                let mut field = json!({ "label": spec.label, "type": spec.kind, "default": default[spec.name] });
                if let Some((minimum, maximum)) = options::range(spec, target) {
                    field["min"] = minimum.into();
                    field["max"] = maximum.into();
                }
                let choices = options::choices(spec, target);
                if !choices.is_empty() {
                    field["choices"] = json!(choices);
                    if matches!(spec.name, "audio_codec" | "video_codec") { field["automatic"] = choices[0].into(); }
                }
                fields.insert(spec.name.into(), field);
            }
            result["available"] = unavailable.is_none().into();
            result["unavailable_reason"] = unavailable.into();
            result["engine"] = json!(engine);
            result["note"] = note.into();
            result["options"] = fields.into();
            if let Some(warning) = warning { result["warning"] = warning.into(); }
        } else {
            let from: Vec<_> = registry::source_formats().filter(|source| {
                registry::route(source, target).is_some_and(|engine| unavailable(engine, source, target).is_none())
            }).collect();
            result["available"] = (!from.is_empty()).into();
            result["available_from"] = json!(from);
        }
        Some(result)
    }).collect()
}

pub fn require_paths(paths: &[PathBuf], stdin: bool, manifest: Option<&Path>) -> Result<()> {
    let modes =
        usize::from(!paths.is_empty()) + usize::from(stdin) + usize::from(manifest.is_some());
    if modes != 1 {
        bail!("Supply paths, --stdin, or --manifest.");
    }
    Ok(())
}

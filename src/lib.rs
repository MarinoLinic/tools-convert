#[cfg(feature = "desktop")]
pub mod desktop;

pub mod batch;
pub mod cancel;
mod data;
mod heif;
mod image_file;
mod media;
mod options;
pub mod pdf_evidence;
mod registry;
mod text;

use anyhow::{Context, Result, bail, ensure};
pub use media::{audio_profiles, encoder, lossy_audio, video_profiles};
pub use options::{OPTIONS, Options, settings};
pub use registry::{Engine, Format, TARGETS, normalize, source_format};
use serde::Serialize;
use serde_json::{Map, Value};
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

#[derive(Debug, Clone)]
pub enum Input {
    Path(PathBuf),
    Bytes {
        name: OsString,
        payload: std::sync::Arc<[u8]>,
        default_directory: Option<PathBuf>,
    },
}

impl Input {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Path(path) => Some(path),
            Self::Bytes { .. } => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Path(path) => path.to_string_lossy().into_owned(),
            Self::Bytes { name, .. } => name.to_string_lossy().into_owned(),
        }
    }

    fn name(&self) -> Option<&OsStr> {
        match self {
            Self::Path(path) => path.file_name(),
            Self::Bytes { name, .. } => Some(name),
        }
    }

    fn format(&self) -> String {
        match self {
            Self::Path(path) => registry::detect_source(path),
            Self::Bytes { name, .. } => source_format(Path::new(name)),
        }
    }

    pub fn size(&self) -> Option<u64> {
        match self {
            Self::Path(path) => path.metadata().ok().map(|meta| meta.len()),
            Self::Bytes { payload, .. } => Some(payload.len() as u64),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub source: Input,
    pub target: String,
    pub options: Options,
    pub source_format: Option<String>,
    pub output: Option<PathBuf>,
}

impl Request {
    pub fn new(source: impl Into<PathBuf>, target: impl Into<String>) -> Self {
        Self {
            source: Input::Path(source.into()),
            target: target.into(),
            options: Options::default(),
            source_format: None,
            output: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Job {
    #[serde(skip)]
    pub source: Input,
    pub output: PathBuf,
    pub source_bytes: u64,
    pub source_format: String,
    pub engine: Engine,
    pub target: String,
    #[serde(skip)]
    pub options: Options,
    #[serde(skip)]
    original_extension: Option<OsString>,
}

fn describe(request: Request) -> Result<Job> {
    if let Some(path) = request.source.path() {
        let metadata = path.metadata().context("Read source file")?;
        ensure!(metadata.is_file(), "Input is not a regular file.");
    }
    let name = request.source.name().context("Source has no file name")?;
    if request.source.path().is_none() {
        ensure!(
            Path::new(name).file_name() == Some(name),
            "Choose a local input filename without a folder."
        );
    }
    let suffix = Path::new(name)
        .extension()
        .unwrap_or_default()
        .to_os_string();
    let suffix_text = registry::original_extension(Path::new(name));
    let source_bytes = request.source.size().context("Read source size")?;
    let source_format = request
        .source_format
        .as_deref()
        .map(normalize)
        .unwrap_or_else(|| request.source.format());
    ensure!(
        valid_format(&source_format),
        "Input format must be an extension without path separators."
    );
    let specified = normalize(&request.target);
    let preserve =
        specified == "same" || (source_format == "ts-code" && specified == normalize(suffix_text));
    let target = if preserve {
        source_format.clone()
    } else {
        specified
    };
    ensure!(
        valid_format(&target),
        "Output format must be an extension without path separators."
    );
    ensure!(
        !target.is_empty() || preserve,
        "Use --to same for an extensionless file."
    );
    let same = source_format == target;
    let suffix_needs_copy = ["apng", "aifc", "vob", "m2ts", "mts", "asf", "m4b"]
        .iter()
        .any(|item| suffix_text.eq_ignore_ascii_case(item));
    ensure!(
        !request.options.copy || same,
        "Copy unchanged requires the same input and output format."
    );
    let mut engine = registry::route(&source_format, &target)
        .with_context(|| format!("No conversion from .{source_format} to .{target}."))?;
    if request.options.copy || preserve && suffix_needs_copy {
        engine = Engine::Copy;
    }
    request.options.validate(&source_format, &target, engine)?;
    let defaults = request.options == Options::default();
    if same
        && defaults
        && (matches!(engine, Engine::Text)
            || matches!(
                target.as_str(),
                "pdf" | "xlsx" | "ods" | "docx" | "odt" | "epub" | "rtf" | "html" | "md"
            ))
    {
        engine = Engine::Copy;
    }
    if let Some(reason) = unavailable(engine, &source_format, &target) {
        if same && defaults {
            engine = Engine::Copy;
        } else {
            bail!("{reason}");
        }
    }
    Ok(Job {
        source: request.source,
        output: request.output.unwrap_or_default(),
        source_bytes,
        source_format,
        engine,
        target,
        options: request.options,
        original_extension: preserve.then_some(suffix),
    })
}

fn valid_format(format: &str) -> bool {
    format.chars().all(|value| {
        !value.is_control()
            && !matches!(value, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
    })
}

pub fn route_for(source: &str, target: &str) -> Option<Engine> {
    let normalized = normalize(source);
    if target == "same" {
        return Some(Engine::Copy);
    }
    registry::route(&normalized, &normalize(target))
}

pub fn formats(source: &str) -> Vec<&'static str> {
    registry::formats(source)
}

fn lexists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn absolutize(path: &Path) -> Result<PathBuf> {
    let expanded = if let Ok(relative) = path.strip_prefix("~") {
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(|home| PathBuf::from(home).join(relative))
            .unwrap_or_else(|| path.to_owned())
    } else {
        path.to_owned()
    };
    if expanded.is_absolute() {
        Ok(expanded)
    } else {
        Ok(std::env::current_dir()?.join(expanded))
    }
}

fn path_key(path: &Path) -> Result<OsString> {
    fn resolve(path: &Path) -> PathBuf {
        use std::path::Component;
        if let Ok(resolved) = path.canonicalize() {
            return resolved;
        }
        if let Some(parent) = path.parent() {
            if let Some(Component::ParentDir) = path.components().next_back() {
                let mut resolved = resolve(parent);
                resolved.pop();
                return resolved;
            }
            if let Some(name) = path.file_name() {
                return resolve(parent).join(name);
            }
        }
        path.to_owned()
    }
    let resolved = resolve(&absolutize(path)?);
    if cfg!(windows) {
        return Ok(OsString::from(resolved.to_string_lossy().to_lowercase()));
    }
    Ok(resolved.into_os_string())
}

impl Job {
    pub fn report(&self) -> Value {
        let (note, warning) =
            registry::engine_description(self.engine, &self.source_format, &self.target);
        let mut value = serde_json::json!({
            "input": self.source.label(), "source_bytes": self.source_bytes, "from": self.source_format,
            "to": self.target, "output": self.output, "engine": self.engine, "note": note, "status": "ready"
        });
        if self.engine == Engine::Copy {
            value["estimated_bytes"] = self.source_bytes.into();
        }
        if let Some(warning) = warning {
            value["warning"] = warning.into();
        }
        value
    }

    fn destination(&self, directory: &Path, number: u64) -> Result<PathBuf> {
        let name = Path::new(self.source.name().context("Source has no file name")?);
        let stem = name.file_stem().context("Source has no file stem")?;
        let mut new_name = stem.to_owned();
        if number > 1 {
            new_name.push(format!(" ({number})"));
        }
        let extension = self
            .original_extension
            .as_deref()
            .unwrap_or_else(|| OsStr::new(&self.target));
        if !extension.is_empty() {
            new_name.push(".");
            new_name.push(extension);
        }
        Ok(directory.join(new_name))
    }
}

pub fn plan(source: &Path, target: &str, output_dir: &Path) -> Result<Job> {
    let mut job = describe(Request::new(source, target))?;
    job.output = job.destination(output_dir, 1)?;
    ensure!(
        path_key(&job.output)? != path_key(source)?,
        "The output would overwrite the input."
    );
    Ok(job)
}

pub fn path_target_status(source: &str, target: &str) -> Option<String> {
    if target == "same" {
        return None;
    }
    let source = normalize(source);
    let target = normalize(target);
    registry::route(&source, &target)
        .map(|engine| unavailable(engine, &source, &target))
        .unwrap_or_else(|| Some(format!("No conversion from .{source} to .{target}.")))
}

pub(crate) fn tool_path(name: &str) -> Option<PathBuf> {
    let variable = format!("FILE_CONVERT_{}", name.to_ascii_uppercase());
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let configured = std::env::var_os(variable);
    if let Some(raw) = &configured {
        let path = PathBuf::from(raw);
        if path.components().count() > 1 || path.is_absolute() {
            return path.is_file().then_some(path);
        }
    } else if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        let bundled = parent.join("engines").join(&file);
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    let wanted = configured.unwrap_or_else(|| file.into());
    std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|directory| directory.join(&wanted))
            .find(|path| path.is_file())
    })
}

pub(crate) fn command(name: &str) -> Result<Command> {
    let tool = tool_path(name).with_context(|| format!("Install {name} and add it to PATH."))?;
    let mut command = Command::new(tool);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    Ok(command)
}

pub(crate) fn run_command(command: &mut Command) -> Result<Output> {
    let name = Path::new(command.get_program())
        .file_name()
        .unwrap_or(command.get_program())
        .to_string_lossy()
        .into_owned();
    cancel::check()?;
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Start {name}"))?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let result = std::thread::scope(|scope| -> Result<Output> {
        let read = |stream: &mut dyn Read| -> std::io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let output = scope.spawn(move || read(&mut stdout));
        let errors = scope.spawn(move || read(&mut stderr));
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if cancel::requested() {
                let _ = child.kill();
                break child.wait()?;
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        let stdout = output.join().expect("read tool stdout")?;
        let stderr = errors.join().expect("read tool stderr")?;
        cancel::check()?;
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    })?;
    if !result.status.success() {
        let error = String::from_utf8_lossy(&result.stderr);
        let error = error.trim();
        let last: String = error
            .chars()
            .rev()
            .take(2200)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        ensure!(!last.is_empty(), "{name} returned {}.", result.status);
        bail!("{name}: {last}");
    }
    Ok(result)
}

pub(crate) fn unavailable(engine: Engine, source: &str, target: &str) -> Option<String> {
    let required: &[&str] = match engine {
        Engine::Media => &["ffmpeg", "ffprobe"],
        Engine::Document | Engine::DocumentPdf => &["pandoc"],
        Engine::Image if source == "avif" || target == "avif" => &["ffmpeg"],
        _ => &[],
    };
    if engine == Engine::Image
        && (source == "heic" || target == "heic")
        && !heif::available(source == "heic", target == "heic")
    {
        return Some("libheif with HEVC support is required.".into());
    }
    if engine == Engine::Pdf && !image_file::pdfium_available() {
        return Some(
            "PDFium is required. Set FILE_CONVERT_PDFIUM or install the library beside the app."
                .into(),
        );
    }
    required
        .iter()
        .find(|name| tool_path(name).is_none())
        .map(|name| format!("Install {name} and add it to PATH."))
}

pub fn execute(job: &Job) -> Result<PathBuf> {
    execute_details(job)?;
    Ok(job.output.clone())
}

pub(crate) fn execute_details(job: &Job) -> Result<Map<String, Value>> {
    cancel::check()?;
    let parent = job
        .output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    ensure!(
        !lexists(&job.output),
        "Output appeared after planning: {}",
        job.output.display()
    );

    let stage = tempfile::Builder::new()
        .prefix(".file-convert-")
        .tempdir_in(parent)?;
    let owned_input;
    let source = match &job.source {
        Input::Path(path) => path.as_path(),
        Input::Bytes { payload, .. } => {
            owned_input = stage.path().join(format!("input.{}", job.source_format));
            fs::write(&owned_input, payload)?;
            owned_input.as_path()
        }
    };
    let staged = if job.engine == Engine::Copy {
        stage.path().join("result")
    } else {
        stage.path().join(format!("result.{}", job.target))
    };
    let mut details = match job.engine {
        Engine::Copy => {
            fs::copy(source, &staged)?;
            Map::new()
        }
        Engine::Media => media::convert(source, &staged, job)?,
        Engine::Image => image_file::convert_image(source, &staged, job)?,
        Engine::Pdf => image_file::convert_pdf(source, &staged, job)?,
        Engine::Data => {
            data::convert(source, &staged, job)?;
            Map::new()
        }
        Engine::Text => {
            text::convert(source, &staged, job)?;
            Map::new()
        }
        Engine::Document | Engine::DocumentPdf => text::convert_document(source, &staged, job)?,
    };
    cancel::check()?;
    let bytes = fs::metadata(&staged)?.len();
    ensure!(
        bytes > 0 || job.engine == Engine::Copy || matches!(job.target.as_str(), "txt" | "jsonl"),
        "The engine produced an empty file."
    );
    fs::OpenOptions::new()
        .write(true)
        .open(&staged)?
        .sync_all()?;
    tempfile::TempPath::try_from_path(staged)?
        .persist_noclobber(&job.output)
        .with_context(|| {
            format!(
                "Publish {} without replacing an existing file",
                job.output.display()
            )
        })?;
    details.insert("bytes".into(), bytes.into());
    Ok(details)
}

pub(crate) struct Planner {
    protected: HashSet<OsString>,
    explicit: std::collections::HashMap<OsString, usize>,
    reserved: HashSet<OsString>,
}

impl Planner {
    pub(crate) fn new(requests: &[Request]) -> Result<Self> {
        let protected = requests
            .iter()
            .filter_map(|request| request.source.path())
            .map(path_key)
            .collect::<Result<_>>()?;
        let mut explicit = std::collections::HashMap::new();
        for path in requests
            .iter()
            .filter_map(|request| request.output.as_deref())
        {
            *explicit.entry(path_key(path)?).or_insert(0) += 1;
        }
        let reserved = explicit.keys().cloned().collect();
        Ok(Self {
            protected,
            explicit,
            reserved,
        })
    }

    pub(crate) fn item(&mut self, request: Request, directory: Option<&Path>) -> Result<Job> {
        let mut planned = describe(request)?;
        if !planned.output.as_os_str().is_empty() {
            planned.output = absolutize(&planned.output)?;
            let key = path_key(&planned.output)?;
            let actual = registry::original_extension(&planned.output);
            let correct = match planned.original_extension.as_deref() {
                Some(extension) => extension.to_string_lossy().eq_ignore_ascii_case(actual),
                None => normalize(actual) == planned.target,
            };
            ensure!(
                correct,
                "The output extension must match the selected format."
            );
            ensure!(
                !self.protected.contains(&key),
                "The output would replace a batch input."
            );
            ensure!(
                self.explicit[&key] == 1,
                "More than one item names this exact output."
            );
            ensure!(
                !lexists(&planned.output),
                "The requested output already exists."
            );
        } else {
            let default_directory = || match &planned.source {
                Input::Path(path) => path.parent().unwrap_or(Path::new(".")).join("Converted"),
                Input::Bytes {
                    default_directory, ..
                } => default_directory
                    .clone()
                    .unwrap_or_else(|| "Converted".into()),
            };
            let base = absolutize(
                &directory
                    .map(Path::to_owned)
                    .unwrap_or_else(default_directory),
            )?;
            for index in 1..=100_000 {
                let candidate = planned.destination(&base, index)?;
                let key = path_key(&candidate)?;
                if !self.reserved.contains(&key)
                    && !self.protected.contains(&key)
                    && !lexists(&candidate)
                {
                    planned.output = candidate;
                    self.reserved.insert(key);
                    break;
                }
            }
            ensure!(
                !planned.output.as_os_str().is_empty(),
                "No available destination name."
            );
        }
        if let Some(parent) = planned.output.parent() {
            for component in parent
                .ancestors()
                .filter(|path| !path.as_os_str().is_empty())
            {
                match component.metadata() {
                    Ok(meta) if !meta.is_dir() => {
                        bail!("An output folder component is occupied by a file.")
                    }
                    Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
                    _ => {}
                }
            }
        }
        Ok(planned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_exact_copy_preserves_bytes_and_never_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.UNKNOWN");
        fs::write(&source, [0, 25, 255]).unwrap();
        let job = plan(&source, "same", &dir.path().join("out")).unwrap();
        assert_eq!(execute(&job).unwrap().file_name(), source.file_name());
        assert_eq!(fs::read(&job.output).unwrap(), vec![0, 25, 255]);
        assert!(execute(&job).is_err());
        assert_eq!(fs::read(source).unwrap(), fs::read(&job.output).unwrap());
    }

    #[test]
    fn compatibility_uses_a_directed_graph() {
        assert!(formats(".PDF").contains(&"txt"));
        assert!(formats(".JPEG").contains(&"png"));
        assert!(formats("mov").contains(&"wav"));
        assert!(!formats("wav").contains(&"mp4"));
    }
}

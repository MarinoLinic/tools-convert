#[cfg(feature = "desktop")]
pub mod desktop;

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub const TARGETS: &[&str] = &[
    "same", "png", "jpg", "webp", "bmp", "tiff", "wav", "mp3", "flac", "opus", "m4a", "mp4", "mkv",
    "webm",
];
const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tiff", "gif"];
const AUDIO: &[&str] = &["wav", "mp3", "flac", "opus", "ogg", "m4a", "aac", "aiff"];
const VIDEO: &[&str] = &["mp4", "mkv", "mov", "webm", "avi", "m4v", "mpeg", "mpg"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Copy,
    Ffmpeg,
}

#[derive(Debug, Clone, Serialize)]
pub struct Job {
    pub source: PathBuf,
    pub output: PathBuf,
    pub source_bytes: u64,
    pub engine: Engine,
    pub target: String,
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn engine(source: &str, target: &str) -> Result<Engine> {
    if target == "same" {
        return Ok(Engine::Copy);
    }
    ensure!(
        TARGETS.contains(&target),
        "Unsupported target format: {target}"
    );
    let valid = (IMAGES.contains(&source) && IMAGES.contains(&target))
        || ((AUDIO.contains(&source) || VIDEO.contains(&source)) && AUDIO.contains(&target))
        || (VIDEO.contains(&source) && VIDEO.contains(&target));
    ensure!(valid, "No Rust conversion route from {source} to {target}");
    Ok(Engine::Ffmpeg)
}

pub fn plan(source: &Path, target: &str, output_dir: &Path) -> Result<Job> {
    let metadata = source.metadata().context("Read source file")?;
    ensure!(metadata.is_file(), "Choose a regular source file");
    let target = target.trim_start_matches('.').to_ascii_lowercase();
    let engine = engine(&extension(source), &target)?;
    let mut name = PathBuf::from(source.file_name().context("Source has no file name")?);
    if engine == Engine::Ffmpeg {
        name.set_extension(&target);
    }
    let output = output_dir.join(name);
    Ok(Job {
        source: source.canonicalize()?,
        output,
        source_bytes: metadata.len(),
        engine,
        target,
    })
}

pub fn formats(source: &str) -> Vec<&'static str> {
    let source = source.trim_start_matches('.').to_ascii_lowercase();
    TARGETS
        .iter()
        .copied()
        .filter(|target| engine(&source, target).is_ok())
        .collect()
}

pub fn execute(job: &Job) -> Result<PathBuf> {
    let parent = job
        .output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let suffix = job
        .output
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| format!(".{ext}"))
        .unwrap_or_default();
    let stage = tempfile::Builder::new()
        .suffix(&suffix)
        .tempfile_in(parent)?;
    match job.engine {
        Engine::Copy => {
            fs::copy(&job.source, stage.path())?;
        }
        Engine::Ffmpeg => {
            let mut cmd = Command::new("ffmpeg");
            cmd.args([
                "-hide_banner",
                "-nostdin",
                "-loglevel",
                "error",
                "-y",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(&job.source);
            if IMAGES.contains(&job.target.as_str()) {
                cmd.args(["-frames:v", "1"]);
            }
            if AUDIO.contains(&job.target.as_str()) {
                cmd.args(["-map", "0:a:0", "-vn"]);
            }
            if job.target == "mp4" {
                cmd.args(["-c:v", "libx264", "-c:a", "aac", "-movflags", "+faststart"]);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            let output = cmd
                .arg(stage.path())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .output()
                .context("Start FFmpeg from PATH")?;
            if !output.status.success() {
                bail!("FFmpeg: {}", String::from_utf8_lossy(&output.stderr).trim());
            }
            ensure!(
                stage.path().metadata()?.len() != 0,
                "FFmpeg produced an empty file"
            );
        }
    }
    stage.as_file().sync_all()?;
    stage.persist_noclobber(&job.output).with_context(|| {
        format!(
            "Publish {} without replacing an existing file",
            job.output.display()
        )
    })?;
    Ok(job.output.clone())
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
        assert_eq!(formats(".PDF"), vec!["same"]);
        assert!(formats(".JPEG").contains(&"png"));
        assert!(formats("mov").contains(&"wav"));
        assert!(!formats("wav").contains(&"mp4"));
    }
}

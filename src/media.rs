use crate::{Job, command, registry, run_command};
use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};
use std::{path::Path, process::Command, sync::Mutex};

const DEMUXERS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpeg,mpegts,mpegtsraw,asf,flv,m4v,wav,mp3,flac,aac,ogg,aiff,gif";
static ENCODE_SLOT: Mutex<()> = Mutex::new(());

pub fn video_profiles(target: &str) -> &'static [(&'static str, &'static str)] {
    match target {
        "mp4" | "mov" => &[("h264", "libx264"), ("h265", "libx265")],
        "mkv" => &[
            ("h264", "libx264"),
            ("h265", "libx265"),
            ("vp9", "libvpx-vp9"),
        ],
        "webm" => &[("vp9", "libvpx-vp9"), ("vp8", "libvpx")],
        "avi" => &[("mpeg4", "mpeg4"), ("mjpeg", "mjpeg")],
        "mpeg" => &[("mpeg2", "mpeg2video"), ("mpeg1", "mpeg1video")],
        "wmv" => &[("wmv2", "wmv2"), ("wmv1", "wmv1")],
        "ts" => &[("h264", "libx264"), ("mpeg2", "mpeg2video")],
        "flv" => &[("h264", "libx264"), ("flv1", "flv")],
        "3gp" => &[("mpeg4", "mpeg4"), ("h264", "libx264")],
        _ => &[],
    }
}

pub fn audio_profiles(target: &str) -> &'static [(&'static str, &'static str)] {
    match target {
        "mp4" => &[("aac", "aac"), ("alac", "alac"), ("none", "")],
        "mov" => &[
            ("aac", "aac"),
            ("alac", "alac"),
            ("pcm16", "pcm_s16le"),
            ("none", ""),
        ],
        "mkv" => &[
            ("aac", "aac"),
            ("opus", "libopus"),
            ("flac", "flac"),
            ("none", ""),
        ],
        "webm" => &[("opus", "libopus"), ("vorbis", "libvorbis"), ("none", "")],
        "avi" => &[("mp3", "libmp3lame"), ("pcm16", "pcm_s16le"), ("none", "")],
        "mpeg" => &[("mp2", "mp2"), ("none", "")],
        "wmv" => &[("wmav2", "wmav2"), ("wmav1", "wmav1"), ("none", "")],
        "ts" => &[("aac", "aac"), ("mp2", "mp2"), ("none", "")],
        "flv" | "3gp" => &[("aac", "aac"), ("none", "")],
        "mp3" => &[("mp3", "libmp3lame")],
        "wav" => &[
            ("pcm16", "pcm_s16le"),
            ("pcm24", "pcm_s24le"),
            ("float32", "pcm_f32le"),
        ],
        "flac" => &[("flac", "flac")],
        "m4a" => &[("aac", "aac"), ("alac", "alac")],
        "aac" => &[("aac", "aac")],
        "ogg" => &[("vorbis", "libvorbis")],
        "opus" => &[("opus", "libopus")],
        "aiff" => &[("pcm16", "pcm_s16be"), ("pcm24", "pcm_s24be")],
        "wma" => &[("wmav2", "wmav2"), ("wmav1", "wmav1")],
        _ => &[],
    }
}

pub fn encoder(
    profiles: &'static [(&str, &'static str)],
    choice: Option<&str>,
) -> Option<&'static str> {
    match choice {
        Some(selection) => profiles
            .iter()
            .find(|(name, _)| *name == selection)
            .map(|(_, encoder)| *encoder),
        None => profiles.first().map(|(_, encoder)| *encoder),
    }
}

pub fn lossy_audio(codec: &str) -> bool {
    matches!(
        codec,
        "aac" | "libmp3lame" | "libopus" | "libvorbis" | "mp2" | "wmav1" | "wmav2"
    )
}

fn policy(command: &mut Command) -> &mut Command {
    command.args(["-protocol_whitelist", "file", "-format_whitelist", DEMUXERS])
}

fn probe(path: &Path, flags: &[&str]) -> Result<Value> {
    let mut cmd = command("ffprobe")?;
    let result = run_command(
        policy(cmd.args(["-v", "error"]))
            .args(flags)
            .args(["-show_streams", "-show_format", "-of", "json"])
            .arg(path),
    )?;
    serde_json::from_slice(&result.stdout).context("Read FFprobe stream information")
}

fn first_stream(probe: &Value, kind: &str) -> Option<u64> {
    stream_details(probe, kind)?.get("index")?.as_u64()
}

fn stream_details<'a>(probe: &'a Value, kind: &str) -> Option<&'a Value> {
    probe["streams"].as_array()?.iter().find(|stream| {
        stream["codec_type"] == kind && stream["disposition"]["attached_pic"].as_u64() != Some(1)
    })
}

fn scale(width: Option<u32>, height: Option<u32>, multiple: u32) -> Option<String> {
    (width.is_some() || height.is_some()).then(|| {
        format!("scale={}:{}:force_original_aspect_ratio=decrease:force_divisible_by={multiple}:flags=lanczos",
            width.unwrap_or(8192), height.unwrap_or(8192))
    })
}

fn configure_video(cmd: &mut Command, job: &Job, index: u64) -> Result<()> {
    let options = &job.options;
    let codec = encoder(video_profiles(&job.target), options.video_codec.as_deref())
        .context("Unsupported video encoder")?;
    let mut filter = scale(options.width, options.height, 2)
        .unwrap_or_else(|| "pad=ceil(iw/2)*2:ceil(ih/2)*2".into());
    if let Some(fps) = options.fps {
        filter.push_str(&format!(",fps={fps}"));
    }
    let pixel_format = if codec == "mjpeg" {
        "yuvj420p"
    } else {
        "yuv420p"
    };
    cmd.arg("-map").arg(format!("0:{index}")).args([
        "-c:v",
        codec,
        "-pix_fmt",
        pixel_format,
        "-vf",
        &filter,
        "-threads",
        "4",
    ]);
    if let Some(frames) = options.keyframe_interval {
        cmd.arg("-g").arg(frames.to_string());
    }
    if let Some(bitrate) = options.video_bitrate {
        cmd.arg("-b:v").arg(format!("{bitrate}k"));
    }
    if matches!(codec, "libx264" | "libx265") {
        cmd.args(["-preset", options.preset.as_deref().unwrap_or("fast")]);
        if options.video_bitrate.is_none() {
            cmd.arg("-crf").arg(
                (34. - 0.16 * f64::from(options.quality))
                    .round()
                    .to_string(),
            );
        }
        if codec == "libx265" {
            cmd.args(["-x265-params", "pools=4"]);
            if matches!(job.target.as_str(), "mp4" | "mov") {
                cmd.args(["-tag:v", "hvc1"]);
            }
        }
    } else if matches!(codec, "libvpx-vp9" | "libvpx") {
        cmd.args(["-deadline", "good", "-cpu-used", "3"]);
        if options.video_bitrate.is_none() {
            cmd.args(["-b:v", if codec == "libvpx-vp9" { "0" } else { "2M" }]);
            cmd.arg("-crf").arg(
                (49. - 0.22 * f64::from(options.quality))
                    .round()
                    .to_string(),
            );
        }
    } else if options.video_bitrate.is_none() {
        cmd.arg("-q:v").arg(
            (10. - 0.08 * f64::from(options.quality))
                .round()
                .to_string(),
        );
    }
    if matches!(job.target.as_str(), "mp4" | "mov") {
        match options.mp4_layout.as_deref() {
            Some("fragmented") => {
                cmd.args(["-movflags", "+frag_keyframe+empty_moov"]);
            }
            Some("standard") => {}
            _ => {
                cmd.args(["-movflags", "+faststart"]);
            }
        }
    }
    Ok(())
}

fn configure_audio(cmd: &mut Command, job: &Job, index: u64, video: bool) {
    let options = &job.options;
    let Some(codec) = encoder(audio_profiles(&job.target), options.audio_codec.as_deref())
        .filter(|codec| !codec.is_empty())
    else {
        return;
    };
    cmd.arg("-map")
        .arg(format!("0:{index}"))
        .args(["-c:a", codec]);
    let mut channels = options.channels;
    if lossy_audio(codec) {
        channels = channels.or(Some(2));
        let quality_rate = (f64::from(options.quality) * 2.4).round() as u32;
        let bitrate =
            options
                .audio_bitrate
                .unwrap_or(if video { 160 } else { quality_rate.max(64) });
        cmd.arg("-b:a").arg(format!("{bitrate}k"));
    }
    if let Some(channels) = channels {
        cmd.arg("-ac").arg(channels.to_string());
    }
    if options.sample_rate.is_some() || job.target == "opus" {
        cmd.arg("-ar")
            .arg(options.sample_rate.unwrap_or(48000).to_string());
    }
    if codec == "flac"
        && let Some(level) = options.compression
    {
        cmd.arg("-compression_level").arg(level.to_string());
    }
}

pub(crate) fn convert(input: &Path, output: &Path, job: &Job) -> Result<Map<String, Value>> {
    let _slot = ENCODE_SLOT
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let options = &job.options;
    let target = job.target.as_str();
    let flags = if options.recover {
        &["-fflags", "+genpts+discardcorrupt"][..]
    } else if target == job.source_format {
        &["-fflags", "+genpts"][..]
    } else {
        &[]
    };
    let input = input.canonicalize()?;
    let info = probe(&input, flags)?;
    let video = first_stream(&info, "video");
    let audio = first_stream(&info, "audio");
    let is_video = registry::is_video(target) || target == "gif";
    if is_video {
        ensure!(video.is_some(), "This file has no readable video stream.");
    } else {
        ensure!(audio.is_some(), "This file has no readable audio stream.");
    }

    let mut cmd = command("ffmpeg")?;
    policy(cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-abort_on",
        "empty_output_stream",
    ]))
    .args(flags)
    .args(["-threads", "2", "-i"])
    .arg(&input);
    if options.recover {
        cmd.args(["-max_error_rate", "1"]);
    }
    if target == "gif" {
        let scale = scale(options.width, options.height, 1)
            .unwrap_or_else(|| "scale='min(960,iw)':-1:flags=lanczos".into());
        let filter = format!(
            "[0:{}]fps={},{scale},split[a][b];[a]palettegen=max_colors={}[p];[b][p]paletteuse[result]",
            video.unwrap(),
            options.fps.unwrap_or(15.),
            options.gif_colors.unwrap_or(256)
        );
        cmd.args([
            "-filter_complex_threads",
            "1",
            "-filter_complex",
            &filter,
            "-map",
            "[result]",
            "-an",
            "-loop",
        ])
        .arg(options.gif_loop.unwrap_or(0).to_string());
    } else if let Some(index) = video.filter(|_| is_video) {
        configure_video(&mut cmd, job, index)?;
    } else {
        cmd.arg("-vn");
    }
    if let Some(index) = audio {
        configure_audio(&mut cmd, job, index, is_video);
    }
    let metadata = if options.preserve_metadata { "0" } else { "-1" };
    if target == "wma" || target == "wmv" {
        cmd.args(["-f", "asf"]);
    }
    let output = output
        .parent()
        .context("Missing stage folder")?
        .canonicalize()?
        .join(output.file_name().context("Missing stage name")?);
    let result = run_command(
        cmd.args(["-map_metadata", metadata, "-map_chapters", metadata, "-n"])
            .arg(&output),
    )?;
    let probe = probe(&output, &[])?;
    let video = stream_details(&probe, "video");
    let audio = stream_details(&probe, "audio");
    ensure!(
        if is_video {
            video.is_some()
        } else {
            audio.is_some()
        },
        "The output did not contain the requested stream."
    );
    let codecs: Vec<_> = probe["streams"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|stream| &stream["codec_name"])
        .collect();
    let mut details = Map::new();
    details.insert(
        "duration_seconds".into(),
        probe["format"]["duration"].clone(),
    );
    details.insert("codecs".into(), json!(codecs));
    if let Some(video) = video {
        details.insert("width".into(), video["width"].clone());
        details.insert("height".into(), video["height"].clone());
        details.insert("frame_rate".into(), video["avg_frame_rate"].clone());
    }
    if let Some(audio) = audio {
        details.insert(
            "sample_rate".into(),
            audio["sample_rate"]
                .as_str()
                .and_then(|value| value.parse::<u64>().ok())
                .into(),
        );
        details.insert("channels".into(), audio["channels"].clone());
    }
    let stderr = String::from_utf8_lossy(&result.stderr);
    if !stderr.trim().is_empty() {
        details.insert("decoder_messages".into(), stderr.trim().into());
    }
    Ok(details)
}

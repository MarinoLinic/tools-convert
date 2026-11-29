"""Display sizes and estimate outputs with a known bit rate."""

import math
import subprocess

from .formats import LOSSY_AUDIO, VIDEO_CHOICES, audio_encoder, command
from .media import first_stream, probe, target_audio_bitrate


PCM_BITS = {"pcm_s16le": 16, "pcm_s16be": 16, "pcm_s24le": 24,
            "pcm_s24be": 24, "pcm_f32le": 32}


def byte_label(size):
    if size is None:
        return "—"
    if size < 1024:
        return f"{size} B"
    for unit in ("KiB", "MiB", "GiB", "TiB", "PiB"):
        size /= 1024
        if size < 1024 or unit == "PiB":
            return f"{size:.1f} {unit}"


def can_estimate_media(target, options):
    codec = audio_encoder(target, options.audio_codec)
    if target in VIDEO_CHOICES:
        return options.video_bitrate is not None and (codec is None or codec in LOSSY_AUDIO or codec in PCM_BITS)
    return codec in LOSSY_AUDIO or codec in PCM_BITS


def probe_sizes(executable, path):
    try:
        return probe(lambda args: command(args, capture_output=True, timeout=5, check=True), executable, path)
    except (OSError, subprocess.SubprocessError, ValueError):
        return {}


def positive_number(value):
    try:
        number = float(value)
    except (TypeError, ValueError):
        return None
    return number if math.isfinite(number) and number > 0 else None


def estimate_media_size(target, options, metadata):
    """Payload size only. Actual bit rates and container overhead can vary."""
    if not can_estimate_media(target, options):
        return None
    streams = metadata.get("streams", [])
    audio, video = (first_stream(streams, kind) for kind in ("audio", "video"))
    container_duration = metadata.get("format", {}).get("duration")
    video_output = target in VIDEO_CHOICES
    if (video_output and not video) or (not video_output and not audio):
        return None
    total = 0
    if video_output:
        duration = positive_number(video.get("duration")) or positive_number(container_duration)
        if not duration:
            return None
        total += duration * options.video_bitrate * 1000 / 8
    codec = audio_encoder(target, options.audio_codec)
    if audio and codec:
        duration = positive_number(audio.get("duration")) or positive_number(container_duration)
        if not duration:
            return None
        if codec in LOSSY_AUDIO:
            bits_per_second = target_audio_bitrate(options, video_output) * 1000
        else:
            rate = options.sample_rate or positive_number(audio.get("sample_rate"))
            channels = options.channels or positive_number(audio.get("channels"))
            if not rate or not channels:
                return None
            bits_per_second = rate * channels * PCM_BITS[codec]
        total += duration * bits_per_second / 8
    return round(total) if math.isfinite(total) else None

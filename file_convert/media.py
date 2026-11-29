"""Curated FFmpeg profiles with local-file input and stream validation."""

import json

from .formats import LOSSY_AUDIO, VIDEO_CHOICES, audio_encoder, video_encoder


DEMUXERS = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpeg,mpegts,mpegtsraw,asf,flv,m4v,wav,mp3,flac,aac,ogg,aiff,gif"
INPUT_POLICY = ["-protocol_whitelist", "file", "-format_whitelist", DEMUXERS]
PAD_EVEN = "pad=ceil(iw/2)*2:ceil(ih/2)*2"


def probe(run, executable, path, flags=()):
    result = run([executable, "-v", "error", *INPUT_POLICY, *flags,
                  "-show_streams", "-show_format", "-of", "json", str(path)])
    return json.loads(result.stdout)


def first_stream(streams, kind):
    return next((stream for stream in streams if stream["codec_type"] == kind
                 and not stream.get("disposition", {}).get("attached_pic")), None)


def scale_filter(width, height, *, even):
    multiple = 2 if even else 1
    if not (width or height):
        return None
    return (f"scale={width or 8192}:{height or 8192}:force_original_aspect_ratio=decrease:"
            f"force_divisible_by={multiple}:flags=lanczos")


def video_arguments(stream, target, options):
    codec = video_encoder(target, options.video_codec)
    filters = [scale_filter(options.width, options.height, even=True) or PAD_EVEN]
    if options.fps is not None:
        filters.append(f"fps={options.fps}")
    pixel_format = "yuvj420p" if codec == "mjpeg" else "yuv420p"
    args = ["-map", f"0:{stream['index']}", "-c:v", codec, "-pix_fmt", pixel_format,
            "-vf", ",".join(filters), "-threads", "4"]
    if options.keyframe_interval:
        args += ["-g", str(options.keyframe_interval)]
    if options.video_bitrate:
        args += ["-b:v", f"{options.video_bitrate}k"]
    if codec in ("libx264", "libx265"):
        args += ["-preset", options.preset or "fast"]
        if not options.video_bitrate:
            args += ["-crf", str(round(34 - .16 * options.quality))]
        if codec == "libx265":
            args += ["-x265-params", "pools=4"]
            if target in ("mp4", "mov"):
                args += ["-tag:v", "hvc1"]
    elif codec in ("libvpx-vp9", "libvpx"):
        args += ["-deadline", "good", "-cpu-used", "3"]
        if not options.video_bitrate:
            args += ["-b:v", "0" if codec == "libvpx-vp9" else "2M",
                     "-crf", str(round(49 - .22 * options.quality))]
    elif not options.video_bitrate:
        args += ["-q:v", str(round(10 - .08 * options.quality))]
    return args


def target_audio_bitrate(options, video_output):
    return options.audio_bitrate or (160 if video_output else max(64, round(options.quality * 2.4)))


def audio_arguments(stream, target, codec, options, video_output):
    args = ["-map", f"0:{stream['index']}", "-c:a", codec]
    channels = options.channels
    if codec in LOSSY_AUDIO:
        args += ["-b:a", f"{target_audio_bitrate(options, video_output)}k"]
        channels = channels or 2
    if channels:
        args += ["-ac", str(channels)]
    if options.sample_rate or target == "opus":
        args += ["-ar", str(options.sample_rate or 48000)]
    if codec == "flac" and options.compression is not None:
        args += ["-compression_level", str(options.compression)]
    return args


def convert_media(source, destination, source_type, target, options, run, engines):
    flags = []
    if source_type == target or options.recover:
        flags = ["-fflags", "+genpts+discardcorrupt" if options.recover else "+genpts"]
    info = probe(run, engines.ffprobe, source, flags)
    video = first_stream(info.get("streams", []), "video")
    audio = first_stream(info.get("streams", []), "audio")
    video_output = target in VIDEO_CHOICES or target == "gif"
    if video_output and not video:
        raise ValueError("This file has no readable video stream.")
    if not video_output and not audio:
        raise ValueError("This file has no readable audio stream.")
    args = [engines.ffmpeg, "-hide_banner", "-loglevel", "error", "-nostdin",
            "-abort_on", "empty_output_stream", *INPUT_POLICY, *flags, "-threads", "2",
            "-i", str(source)]
    if options.recover:
        args += ["-max_error_rate", "1"]
    if target == "gif":
        scale = scale_filter(options.width, options.height, even=False) or "scale='min(960,iw)':-1:flags=lanczos"
        args += ["-filter_complex_threads", "1", "-filter_complex",
                 f"[0:{video['index']}]fps={options.fps or 15},{scale},"
                 f"split[a][b];[a]palettegen=max_colors={options.gif_colors or 256}[p];[b][p]paletteuse[result]",
                 "-map", "[result]", "-an", "-loop", str(options.gif_loop if options.gif_loop is not None else 0)]
    elif video_output:
        args += video_arguments(video, target, options)
        if target in ("mp4", "mov"):
            movflags = {"fast-start": "+faststart", "fragmented": "+frag_keyframe+empty_moov",
                        "standard": None}[options.mp4_layout or "fast-start"]
            if movflags:
                args += ["-movflags", movflags]
    else:
        args += ["-vn"]
    if audio and (codec := audio_encoder(target, options.audio_codec)):
        args += audio_arguments(audio, target, codec, options, video_output)
    metadata = "0" if options.preserve_metadata else "-1"
    args += ["-map_metadata", metadata, "-map_chapters", metadata, "-n", str(destination)]
    result = run(args)
    converted = probe(run, engines.ffprobe, destination)
    streams = converted.get("streams", [])
    output_video = first_stream(streams, "video")
    output_audio = first_stream(streams, "audio")
    if not (output_video if video_output else output_audio):
        raise ValueError(f"The conversion produced no {'video' if video_output else 'audio'} stream.")
    details = {"duration_seconds": converted.get("format", {}).get("duration"),
               "codecs": [stream.get("codec_name") for stream in streams]}
    if output_video:
        details.update(width=output_video.get("width"), height=output_video.get("height"),
                       frame_rate=output_video.get("avg_frame_rate"))
    if output_audio:
        details.update(sample_rate=int(output_audio["sample_rate"]), channels=output_audio["channels"])
    if result.stderr.strip():
        details["decoder_messages"] = result.stderr.strip()[-1400:]
    return details

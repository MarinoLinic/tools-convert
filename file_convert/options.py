"""Shared conversion settings, capability descriptions, and validation."""

import codecs
from dataclasses import dataclass, fields, replace
import math

from .formats import AUDIO_CHOICES, LOSSY_AUDIO, VIDEO_CHOICES, audio_encoder


@dataclass(frozen=True)
class Options:
    # Keep the original positional fields in order for existing callers.
    quality: int = 100
    page: int = 1
    dpi: int = 150
    sheet: str | None = None
    encoding: str = "utf-8-sig"
    width: int | None = None
    height: int | None = None
    fps: float | None = None
    video_codec: str | None = None
    audio_codec: str | None = None
    audio_bitrate: int | None = None
    sample_rate: int | None = None
    channels: int | None = None
    preset: str | None = None
    compression: int | None = None
    tiff_compression: str | None = None
    lossless: bool = False
    progressive: bool = False
    recover: bool = False
    bom: bool = False
    compact: bool = False
    copy: bool = False
    video_bitrate: int | None = None
    keyframe_interval: int | None = None
    mp4_layout: str | None = None
    preserve_metadata: bool = False
    gif_colors: int | None = None
    gif_loop: int | None = None
    subsampling: str | None = None
    alpha_quality: int | None = None
    optimize: bool = False
    icc_profile: bool = False
    icon_size: str | None = None
    pdf_pages: str | None = None
    pdf_version: str | None = None
    paper_size: str | None = None
    landscape: bool = False
    pdf_font_size: int | None = None
    pdf_margin: int | None = None
    title: str | None = None
    toc_depth: int | None = None
    chapter_level: int | None = None
    wrap_columns: int | None = None
    html_fragment: bool = False
    output_encoding: str | None = None
    line_ending: str | None = None
    input_delimiter: str | None = None
    delimiter: str | None = None
    sheet_name: str | None = None
    json_indent: int | None = None
    ascii_json: bool = False
    yaml_indent: int | None = None
    yaml_flow: bool = False

    def newline(self, fallback="\n"):
        return {"lf": "\n", "crlf": "\r\n"}.get(self.line_ending, fallback)

    def validate(self):
        for name, value in vars(self).items():
            if value is None and getattr(DEFAULTS, name) is None:
                continue
            field = FIELDS[name]
            if field.kind == "integer" and type(value) is not int:
                raise ValueError(f"{field.label} must be a whole number.")
            if field.kind == "number" and (type(value) not in (int, float)
                                           or (type(value) is float and not math.isfinite(value))):
                raise ValueError(f"{field.label} must be a finite number.")
            if field.kind == "toggle" and type(value) is not bool:
                raise ValueError(f"{field.label} must be true or false.")
            if field.kind in ("text", "choice") and (not isinstance(value, str) or not value.strip()):
                raise ValueError(f"{field.label} must be nonempty text.")
            if field.low is not None and not field.low <= value <= field.high:
                raise ValueError(f"{field.label} must be from {field.low} to {field.high}.")
            if field.choices and value not in field.choices:
                raise ValueError(f"{field.label} must be one of {', '.join(field.choices)}.")
        codecs.lookup(self.encoding)
        if self.output_encoding:
            codecs.lookup(self.output_encoding)


@dataclass(frozen=True)
class Setting:
    label: str
    kind: str = "integer"
    group: str = "Output"
    low: int | None = None
    high: int | None = None
    choices: tuple = ()

    def describe(self, name, target):
        description = {"label": self.label, "type": self.kind,
                       "default": getattr(DEFAULTS, name)}
        if self.low is not None:
            description.update(min=self.low, max=self.high)
        if self.choices:
            description["choices"] = list(self.choices)
        if name in ("video_codec", "audio_codec"):
            choices = VIDEO_CHOICES if name == "video_codec" else AUDIO_CHOICES
            description["automatic"] = next(iter(choices[target]))
        return description


DEFAULTS = Options()
OPTION_NAMES = tuple(field.name for field in fields(Options))
FIELDS = {
    "quality": Setting("Quality (1–100)", low=1, high=100),
    "page": Setting("Page or frame", group="Source", low=1, high=100_000),
    "dpi": Setting("Resolution (DPI)", low=36, high=600),
    "sheet": Setting("Worksheet name or number", "text", "Source"),
    "encoding": Setting("Input text encoding", "text", "Source"),
    "width": Setting("Width (px)", low=2, high=8192),
    "height": Setting("Height (px)", low=2, high=8192),
    "fps": Setting("Frame rate (fps)", "number", low=1, high=120),
    "video_codec": Setting("Encoder", "choice"),
    "audio_codec": Setting("Encoder", "choice", "Audio"),
    "audio_bitrate": Setting("Bit rate (kb/s)", group="Audio", low=32, high=320),
    "sample_rate": Setting("Sample rate (Hz)", group="Audio", low=8000, high=192000),
    "channels": Setting("Channels (1 or 2)", group="Audio", low=1, high=2),
    "preset": Setting("Encoding speed", "choice", choices=("veryfast", "fast", "medium", "slow")),
    "compression": Setting("Compression level", low=0, high=12),
    "tiff_compression": Setting("Compression", "choice", choices=("deflate", "lzw", "none")),
    "lossless": Setting("Lossless WebP", "toggle"),
    "progressive": Setting("Progressive JPEG", "toggle"),
    "recover": Setting("Skip damaged packets", "toggle", "Recovery"),
    "bom": Setting("UTF-8 BOM for Excel", "toggle"),
    "compact": Setting("Compact JSON", "toggle"),
    "copy": Setting("Copy unchanged", "toggle", "File"),
    "video_bitrate": Setting("Bit rate (kb/s)", group="Video", low=64, high=200_000),
    "keyframe_interval": Setting("Keyframe interval (frames)", group="Video", low=1, high=3600),
    "mp4_layout": Setting("Container layout", "choice", "File",
                          choices=("fast-start", "standard", "fragmented")),
    "preserve_metadata": Setting("Keep input metadata", "toggle", "File"),
    "gif_colors": Setting("Palette colors", low=4, high=256),
    "gif_loop": Setting("Repeat count (0 = forever)", low=-1, high=65_535),
    "subsampling": Setting("Chroma subsampling", "choice", choices=("4:4:4", "4:2:2", "4:2:0")),
    "alpha_quality": Setting("Transparency quality", low=0, high=100),
    "optimize": Setting("Optimize JPEG", "toggle"),
    "icc_profile": Setting("Keep embedded color profile", "toggle"),
    "icon_size": Setting("Icon size (px)", "choice", choices=("16", "24", "32", "48", "64", "128", "256")),
    "pdf_pages": Setting("Pages (e.g. 1,3-5)", "text", "Pages"),
    "pdf_version": Setting("PDF version", "choice", "Pages", choices=("1.4", "1.5", "1.6", "1.7")),
    "paper_size": Setting("Paper size", "choice", "Layout", choices=("a4", "letter", "legal")),
    "landscape": Setting("Landscape orientation", "toggle", "Layout"),
    "pdf_font_size": Setting("Font size (pt)", group="Layout", low=6, high=36),
    "pdf_margin": Setting("Page margins (pt)", group="Layout", low=12, high=120),
    "title": Setting("Document title", "text"),
    "toc_depth": Setting("Contents depth", low=1, high=6),
    "chapter_level": Setting("Split EPUB at heading level", low=1, high=6),
    "wrap_columns": Setting("Wrap at column", low=20, high=300),
    "html_fragment": Setting("HTML fragment", "toggle"),
    "output_encoding": Setting("Output text encoding", "text"),
    "line_ending": Setting("Line endings", "choice", choices=("lf", "crlf")),
    "input_delimiter": Setting("Input delimiter", "choice", "Source",
                               choices=("comma", "tab", "semicolon", "pipe")),
    "delimiter": Setting("Output delimiter", "choice", choices=("comma", "tab", "semicolon", "pipe")),
    "sheet_name": Setting("Output worksheet name", "text"),
    "json_indent": Setting("JSON indentation", low=0, high=8),
    "ascii_json": Setting("Escape non-ASCII characters", "toggle"),
    "yaml_indent": Setting("YAML indentation", low=2, high=8),
    "yaml_flow": Setting("YAML flow style", "toggle"),
}
COMPRESSION_LEVELS = {"png": 9, "webp": 6, "avif": 10, "flac": 12}
WORKBOOKS = {"xls", "xlsx", "xlsb", "ods"}
BINARY_DOCUMENTS = {"docx", "odt", "epub", "pdf"}


def option_fields(source, target, route, engines=None):
    """A route's editable settings. Codec-dependent rules are checked separately."""
    names = ["copy"] if source == target else []
    overrides = {}
    if route.engine == "copy":
        return {}
    if route.engine == "media":
        overrides.update({key: replace(FIELDS[key], group="Video")
                          for key in ("quality", "width", "height", "fps", "preset")})
        if target in VIDEO_CHOICES:
            choices = VIDEO_CHOICES[target]
            if len(choices) > 1:
                overrides["video_codec"] = Setting("Encoder", "choice", "Video",
                                                   choices=available_choices(choices, engines))
                names.append("video_codec")
            names.extend(("quality", "video_bitrate", "width", "height", "fps", "keyframe_interval"))
            if any(encoder in ("libx264", "libx265") for encoder in choices.values()):
                names.append("preset")
        elif target == "gif":
            names.extend(("width", "height", "fps", "gif_colors", "gif_loop"))
        if target in AUDIO_CHOICES:
            choices = AUDIO_CHOICES[target]
            if len(choices) > 1:
                overrides["audio_codec"] = Setting("Encoder", "choice", "Audio",
                                                   choices=available_choices(choices, engines))
                names.append("audio_codec")
            if any(encoder in LOSSY_AUDIO for encoder in choices.values()):
                names.append("audio_bitrate")
                if target not in VIDEO_CHOICES:
                    overrides["quality"] = replace(FIELDS["quality"], group="Audio")
                    names.append("quality")
            names.extend(("sample_rate", "channels"))
        names.extend(("recover", "preserve_metadata"))
        if target in ("mp4", "mov"):
            names.append("mp4_layout")
    if source == target == "pdf":
        names.extend(("pdf_pages", "pdf_version"))
    elif route.engine in ("image", "pdf") and target != "txt":
        if target != "ico":
            names.extend(("width", "height"))
        if source != "svg":
            names.append("page")
        if source == "pdf" or target == "pdf":
            names.append("dpi")
        if target in ("jpg", "webp", "avif", "heic", "pdf"):
            names.append("quality")
            if target == "jpg":
                overrides["quality"] = replace(FIELDS["quality"], label="JPEG quality (1–100)")
        if target in ("jpg", "png", "tiff", "webp", "avif", "heic"):
            names.append("icc_profile")
        names.extend({"jpg": ("progressive", "optimize", "subsampling"),
                      "webp": ("lossless", "alpha_quality"),
                      "avif": ("subsampling",), "tiff": ("tiff_compression",),
                      "gif": ("gif_colors",), "ico": ("icon_size",)}.get(target, ()))
    if target in COMPRESSION_LEVELS and route.engine in ("media", "image", "pdf"):
        maximum = COMPRESSION_LEVELS[target]
        group = "Audio" if target == "flac" else "Output"
        label = f"Compression level (0–{maximum})"
        if target == "avif":
            label = f"Compression effort (0–{maximum})"
        overrides["compression"] = Setting(label, group=group, low=0, high=maximum)
        names.append("compression")
    if route.engine == "data":
        if source in WORKBOOKS:
            names.append("sheet")
        if source in ("csv", "tsv"):
            names.append("input_delimiter")
        if target in ("csv", "tsv"):
            names.extend(("bom", "delimiter", "output_encoding", "line_ending"))
        elif target == "json":
            names.extend(("compact", "json_indent", "ascii_json", "line_ending"))
        elif target == "jsonl":
            names.extend(("ascii_json", "line_ending"))
        elif target == "yaml":
            names.extend(("yaml_indent", "yaml_flow", "line_ending"))
        elif target in ("xlsx", "ods"):
            names.append("sheet_name")
    if route.engine in ("document", "document-pdf", "text"):
        if target in ("html", "epub", "docx", "odt", "pdf"):
            names.append("title")
        if target == "html":
            names.append("html_fragment")
        if route.engine == "document" and target in ("html", "epub", "docx", "odt"):
            names.append("toc_depth")
        if route.engine == "document" and target in ("md", "txt", "html"):
            names.append("wrap_columns")
        if target == "epub":
            names.append("chapter_level")
        if target == "pdf":
            names.extend(("paper_size", "landscape", "pdf_font_size", "pdf_margin"))
    literal_text = route.engine == "text" and source == target
    if target == "txt" or literal_text or (route.engine in ("document", "text") and target in ("md", "html", "rtf")):
        names.append("line_ending")
    if target == "txt" or literal_text:
        names.append("output_encoding")
    if route.engine in ("data", "document", "document-pdf", "text") and source not in (
            WORKBOOKS | BINARY_DOCUMENTS):
        names.append("encoding")
    return {name: overrides.get(name, FIELDS[name]) for name in names}


def available_choices(choices, engines):
    return tuple(key for key, encoder in choices.items()
                 if not engines or encoder is None or encoder in engines.encoders)


def inactive_fields(target, options):
    audio = audio_encoder(target, options.get("audio_codec"))
    if target not in AUDIO_CHOICES:
        return set()
    if not audio:
        return {"audio_bitrate", "channels", "sample_rate"}
    return set() if audio in LOSSY_AUDIO else {"audio_bitrate"}


def validate_options(source, target, route, options):
    options.validate()
    applicable = option_fields(source, target, route)
    inactive = inactive_fields(target, vars(options)) if route.engine == "media" else set()
    if options.copy or route.engine == "copy":
        if any(value != getattr(DEFAULTS, name) for name, value in vars(options).items()
               if name != "copy"):
            raise ValueError("Copy unchanged cannot be combined with conversion settings.")
        return
    if target == "xlsx" and options.sheet_name and (
            len(options.sheet_name) > 31 or any(character in r"[]:*?/\\" for character in options.sheet_name)
    ):
        raise ValueError("Excel worksheet names must be at most 31 characters and omit []:*?/\\.")
    if options.video_bitrate and options.quality != DEFAULTS.quality:
        raise ValueError("Choose a video bit rate or a custom video quality.")
    if options.compact and options.json_indent is not None:
        raise ValueError("Choose compact JSON or indentation.")
    if options.lossless and options.alpha_quality is not None:
        raise ValueError("Transparency quality applies to lossy WebP.")
    if options.bom and options.output_encoding and codecs.lookup(options.output_encoding).name not in (
            "utf-8", "utf-8-sig"):
        raise ValueError("The Excel BOM option requires UTF-8 output.")
    if options.html_fragment and (options.toc_depth is not None or options.title):
        raise ValueError("A document title and table of contents require a complete HTML document.")
    for name, value in vars(options).items():
        if value == getattr(DEFAULTS, name):
            continue
        field = applicable.get(name)
        if field is None or name in inactive:
            raise ValueError(f"{FIELDS[name].label} does not apply to this conversion.")
        if field.choices and value not in field.choices:
            raise ValueError(f"{field.label} for .{target} must be one of {', '.join(field.choices)}.")
        if field.high is not None and value > field.high:
            raise ValueError(f"{field.label} for .{target} must be at most {field.high}.")
    if route.engine == "media" and audio_encoder(target, options.audio_codec) == "libopus":
        if options.sample_rate not in (None, 8000, 12000, 16000, 24000, 48000):
            raise ValueError("Opus sample rate must be 8,000, 12,000, 16,000, 24,000 or 48,000 Hz.")

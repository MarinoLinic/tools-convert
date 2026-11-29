"""The directed conversion graph used by the planner and format picker."""

from dataclasses import dataclass
from functools import cached_property
from importlib.util import find_spec
from pathlib import Path
import os
import re
import shutil
import subprocess


@dataclass(frozen=True)
class Format:
    ext: str
    name: str
    category: str
    aliases: tuple[str, ...] = ()


def formats(category, definitions):
    return {ext: Format(ext, name, category, tuple(aliases))
            for ext, name, *aliases in definitions}


IMAGES = formats("Images", [
    ("png", "PNG image", "apng"), ("jpg", "JPEG image", "jpeg", "jpe", "jfif"),
    ("webp", "WebP image"), ("avif", "AVIF image"), ("heic", "HEIF photo", "heif"),
    ("tiff", "TIFF image", "tif"), ("bmp", "Windows bitmap", "dib"),
    ("gif", "GIF image"), ("ico", "Windows icon"), ("svg", "SVG vector graphic"),
])
VIDEO = formats("Video", [
    ("mp4", "MPEG-4 video", "m4v"), ("mov", "QuickTime video"),
    ("mkv", "Matroska video"), ("webm", "WebM video"), ("avi", "AVI video"),
    ("mpeg", "MPEG video", "mpg", "vob"), ("wmv", "Windows Media Video", "asf"),
    ("ts", "Transport stream", "m2ts", "mts"), ("flv", "Flash video"), ("3gp", "3GPP video"),
])
AUDIO = formats("Audio", [
    ("mp3", "MP3 audio"), ("wav", "Waveform audio"), ("flac", "FLAC audio"),
    ("m4a", "MPEG-4 audio", "m4b"), ("aac", "AAC audio"),
    ("ogg", "Ogg Vorbis audio", "oga"), ("opus", "Opus audio"),
    ("aiff", "AIFF audio", "aif", "aifc"), ("wma", "Windows Media Audio"),
    ("alac", "Apple Lossless audio"),
])
DOCS = formats("Documents", [
    ("txt", "Plain text", "text", "log"), ("md", "Markdown", "markdown", "mdown"),
    ("docx", "Word document"), ("odt", "OpenDocument text"),
    ("rtf", "Rich Text Format"), ("html", "HTML document", "htm"),
    ("epub", "EPUB ebook"), ("pdf", "PDF document"),
    ("ipynb", "Jupyter notebook"),
])
DATA = formats("Data", [
    ("csv", "Comma-separated values"), ("tsv", "Tab-separated values"),
    ("json", "JSON document"), ("jsonl", "JSON Lines", "ndjson"),
    ("yaml", "YAML document", "yml"), ("xlsx", "Excel workbook"),
    ("ods", "OpenDocument spreadsheet"), ("xls", "Excel 97–2003 spreadsheet"),
    ("xlsb", "Excel binary workbook"),
])
CODE_EXTENSIONS = (
    "py pyw pyi js jsx mjs cjs tsx mts cts css scss sass less xml xsl xslt "
    "xhtml sql sh bash zsh fish ps1 bat cmd c h cpp hpp cc cs java kt kts go "
    "rs rb php swift lua r jl dart vue svelte toml ini cfg tex rst make cmake diff "
    "patch dockerfile srt vtt ass ssa"
).split()
CODE = formats("Source code", [(ext, f"{ext.upper()} source") for ext in CODE_EXTENSIONS])
FORMATS = IMAGES | VIDEO | AUDIO | DOCS | DATA | CODE
ALIASES = {alias: fmt.ext for fmt in FORMATS.values() for alias in fmt.aliases}
CATEGORIES = ("Images", "Video", "Audio", "Documents", "Data", "Source code")
SAME = "same"
# These aliases imply a specific profile/container that the canonical writer
# does not necessarily produce. Preserve their bytes for exact-extension output.
EXACT_COPY_EXTENSIONS = {".apng", ".aifc", ".vob", ".m2ts", ".mts", ".asf", ".m4b"}


def normalize(ext: str) -> str:
    ext = ext.strip().lower().lstrip(".")
    return ALIASES.get(ext, ext)


def source_format(path: Path) -> str:
    if path.name.lower() in {"dockerfile", "makefile"}:
        return "dockerfile" if path.name.lower() == "dockerfile" else "make"
    return normalize(path.suffix)


# The overlapping .ts and .mts suffixes are ambiguous. --from ts-code is an
# explicit override. A bounded text sniff gives legitimate TypeScript a route.
FORMATS["ts-code"] = Format("ts-code", "TypeScript source", "Source code")


def detect_source(path: Path) -> str:
    ext = source_format(path)
    if ext == "ts" and path.is_file():
        with path.open("rb") as handle:
            sample = handle.read(8192)
        if b"\0" not in sample:
            try:
                sample.decode("utf-8", errors="strict")
            except UnicodeError:
                pass
            else:
                return "ts-code"
        if sample.startswith((b"\xff\xfe", b"\xfe\xff")):
            return "ts-code"
    return ext


IMAGE_OUTPUTS = tuple(ext for ext in IMAGES if ext != "svg")
VIDEO_CHOICES = {
    "mp4": {"h264": "libx264", "h265": "libx265"},
    "mov": {"h264": "libx264", "h265": "libx265"},
    "mkv": {"h264": "libx264", "h265": "libx265", "vp9": "libvpx-vp9"},
    "webm": {"vp9": "libvpx-vp9", "vp8": "libvpx"},
    "avi": {"mpeg4": "mpeg4", "mjpeg": "mjpeg"},
    "mpeg": {"mpeg2": "mpeg2video", "mpeg1": "mpeg1video"},
    "wmv": {"wmv2": "wmv2", "wmv1": "wmv1"},
    "ts": {"h264": "libx264", "mpeg2": "mpeg2video"},
    "flv": {"h264": "libx264", "flv1": "flv"},
    "3gp": {"mpeg4": "mpeg4", "h264": "libx264"},
}
AUDIO_CHOICES = {
    "mp4": {"aac": "aac", "alac": "alac", "none": None},
    "mov": {"aac": "aac", "alac": "alac", "pcm16": "pcm_s16le", "none": None},
    "mkv": {"aac": "aac", "opus": "libopus", "flac": "flac", "none": None},
    "webm": {"opus": "libopus", "vorbis": "libvorbis", "none": None},
    "avi": {"mp3": "libmp3lame", "pcm16": "pcm_s16le", "none": None},
    "mpeg": {"mp2": "mp2", "none": None},
    "wmv": {"wmav2": "wmav2", "wmav1": "wmav1", "none": None},
    "ts": {"aac": "aac", "mp2": "mp2", "none": None},
    "flv": {"aac": "aac", "none": None},
    "3gp": {"aac": "aac", "none": None},
    "mp3": {"mp3": "libmp3lame"},
    "wav": {"pcm16": "pcm_s16le", "pcm24": "pcm_s24le", "float32": "pcm_f32le"},
    "flac": {"flac": "flac"},
    "m4a": {"aac": "aac", "alac": "alac"},
    "aac": {"aac": "aac"},
    "ogg": {"vorbis": "libvorbis"},
    "opus": {"opus": "libopus"},
    "aiff": {"pcm16": "pcm_s16be", "pcm24": "pcm_s24be"},
    "wma": {"wmav2": "wmav2", "wmav1": "wmav1"},
}
VIDEO_OUTPUTS = VIDEO_CHOICES.keys() | {"gif"}
AUDIO_OUTPUTS = AUDIO_CHOICES.keys() - VIDEO_CHOICES.keys()
LOSSY_AUDIO = {"aac", "libmp3lame", "libopus", "libvorbis", "mp2", "wmav1", "wmav2"}


def video_encoder(target, codec=None):
    choices = VIDEO_CHOICES.get(target, {})
    return choices.get(codec) if codec else next(iter(choices.values()), None)


def audio_encoder(target, codec=None):
    choices = AUDIO_CHOICES.get(target, {})
    return choices.get(codec) if codec else next(iter(choices.values()), None)


PANDOC_FORMATS = {
    "md": "markdown", "docx": "docx", "odt": "odt", "rtf": "rtf",
    "html": "html", "epub": "epub", "ipynb": "ipynb",
}
TABLE_FORMATS = ("csv", "tsv", "xlsx", "ods", "xls", "xlsb")
STRUCTURED_FORMATS = ("json", "jsonl", "yaml")
TABLE_OUTPUTS = ("csv", "tsv", "xlsx", "ods")
DATA_OUTPUTS = TABLE_OUTPUTS + STRUCTURED_FORMATS


@dataclass(frozen=True)
class Route:
    engine: str
    note: str
    warning: str | None = None


COPY_ROUTE = Route("copy", "Copies the original bytes into a new file.")


def route_for(source: str, target: str) -> Route | None:
    if source == target == "pdf":
        return Route("pdf", "Keeps all pages by default. Options can select pages or rewrite the PDF version.")
    if source == target and (source in CODE or source == "ts-code"):
        return Route("text", "Copies source by default. Options can change encoding or line endings.")
    if source == target and (source in VIDEO_OUTPUTS or source in AUDIO_OUTPUTS):
        return Route("media", "Rebuilds the file using the selected encoders. The original stays intact.")
    if source in IMAGES and target in (*IMAGE_OUTPUTS, "pdf"):
        if source == target == "jpg":
            return Route("image", "Re-encodes the JPEG using the selected compression settings.")
        note = "Rasterizes the vector artwork." if source == "svg" else "Uses one frame or page."
        if source != "jpg" and target in ("jpg", "bmp", "pdf"):
            note += " Flattens transparency to white."
        return Route("image", note)
    if source == "pdf" and target in ("txt", "png", "jpg", "webp", "tiff"):
        if target == "txt":
            return Route("pdf", "Extracts selectable text from all pages.",
                         "Extracts text only. Page layout and images are omitted. Scans need OCR.")
        return Route("pdf", "Renders the selected page at the chosen DPI.")
    if source in VIDEO or source == "gif":
        if target == "gif":
            return Route("media", "Creates an animated GIF.", "GIF output omits audio and subtitles.")
        if target in VIDEO_OUTPUTS:
            return Route("media", "Re-encodes the first video and audio streams.")
    if source in VIDEO or source in AUDIO:
        if target in AUDIO_OUTPUTS:
            return Route("media", "Uses the first audio stream. Video, subtitles and artwork are omitted.")
    if source in DATA and target in DATA_OUTPUTS:
        if source in TABLE_FORMATS or target in TABLE_FORMATS:
            if source == target and target in ("xlsx", "ods"):
                note = "Copies the workbook by default. Export options write values from one sheet."
            elif source in ("xlsx", "ods", "xls", "xlsb"):
                note = "Exports tabular values from one sheet. Formula results and formatting may differ."
            else:
                note = "Uses the first table row or object keys as column names."
            return Route("data", note)
        return Route("data", "Converts structured data. JSON Lines uses one value per line.")
    if source == "txt" and target == "txt":
        return Route("text", "Writes a fresh UTF-8 text file.")
    if source in PANDOC_FORMATS or source == "txt":
        if target in (*PANDOC_FORMATS, "txt") and target != "ipynb":
            note = ("Copies the document by default. Output settings rebuild its structure."
                    if source == target else
                    "Converts document structure. Review formatting and embedded media.")
            return Route("document", note)
    if source in PANDOC_FORMATS and target == "pdf":
        return Route("document-pdf", "Creates a PDF with fresh pagination.",
                     "Text-only PDF. Image content and the original page layout are omitted.")
    if source in CODE or source in ("txt", "ts-code"):
        if target in ("txt", "html", "pdf"):
            return Route("text", "Preserves the source as literal text. PDF uses fresh pagination.")
    if source in DATA and target in ("txt", "html", "pdf") and source not in ("xlsx", "xls", "xlsb", "ods"):
        return Route("text", "Presents the original file as literal text.")
    return COPY_ROUTE if source == target else None


OUTPUTS = tuple(fmt for fmt in FORMATS.values()
                if any(route_for(source, fmt.ext) for source in FORMATS if source != fmt.ext))


def executable(name, override):
    configured = os.environ.get(override)
    if configured:
        return shutil.which(configured)
    return shutil.which(name)


def command(args, **kwargs):
    return subprocess.run(args, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
                          encoding="utf-8", errors="replace", **kwargs)


class Engines:
    @cached_property
    def ffmpeg(self):
        return executable("ffmpeg", "FILE_CONVERT_FFMPEG")

    @cached_property
    def ffprobe(self):
        return executable("ffprobe", "FILE_CONVERT_FFPROBE")

    @cached_property
    def pandoc(self):
        if configured := os.environ.get("FILE_CONVERT_PANDOC"):
            return shutil.which(configured)
        if spec := find_spec("pypandoc"):
            bundle = Path(spec.origin).parent / "files" / ("pandoc.exe" if os.name == "nt" else "pandoc")
            if bundle.is_file():
                return str(bundle)
        return shutil.which("pandoc")

    @cached_property
    def encoders(self):
        if not self.ffmpeg:
            return set()
        try:
            result = command([self.ffmpeg, "-hide_banner", "-encoders"],
                             capture_output=True, timeout=10)
        except (OSError, subprocess.TimeoutExpired):
            return set()
        return set(re.findall(r"(?m)^\s*[VAS][A-Z.]{5}\s+(\S+)", result.stdout))

    def unavailable(self, route, source, target, options=None):
        if route.engine == "media":
            if not (self.ffmpeg and self.ffprobe):
                return "FFmpeg and FFprobe are required."
            video = video_encoder(target, options.video_codec if options else None)
            audio = audio_encoder(target, options.audio_codec if options else None)
            required = {"gif"} if target == "gif" else {encoder for encoder in (video, audio) if encoder}
            if missing := required - self.encoders:
                return "FFmpeg encoders missing: " + ", ".join(sorted(missing))
        if route.engine.startswith("document") and not self.pandoc:
            return "Pandoc is required. Run Setup.cmd."
        modules = []
        if route.engine in {"image", "pdf"}:
            modules.append("PIL")
        if route.engine == "pdf":
            modules.append("pypdfium2")
        if route.engine == "image" and "heic" in (source, target):
            modules.append("pillow_heif")
        if route.engine == "image" and source == "svg":
            modules.append("resvg_py")
        if route.engine in {"text", "document-pdf"} and target == "pdf":
            modules.append("reportlab")
        if route.engine == "data":
            if "yaml" in (source, target):
                modules.append("yaml")
            if target == "xlsx" or source == "xlsx":
                modules.append("openpyxl")
            if source in ("xls", "xlsb", "ods"):
                modules.append("python_calamine")
            if target == "ods":
                modules.append("odf")
        if missing := [module for module in modules if find_spec(module) is None]:
            return "Run Setup.cmd to install " + ", ".join(missing) + "."
        return None

    def describe(self):
        return {"ffmpeg": self.ffmpeg, "ffprobe": self.ffprobe, "pandoc": self.pandoc,
                "python_packages": {
                    name: find_spec(name) is not None for name in
                    ("PIL", "pillow_heif", "pypdfium2", "reportlab", "openpyxl",
                     "python_calamine", "yaml", "odf", "resvg_py", "tkinterdnd2")}}

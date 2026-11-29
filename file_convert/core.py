"""Preflight, unique destination planning and bounded batch execution."""

from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass, field
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from threading import Event, Semaphore

from .formats import (COPY_ROUTE, EXACT_COPY_EXTENSIONS, FORMATS, SAME, Engines,
                      detect_source, normalize, route_for, source_format)
from .options import DEFAULTS, Options, validate_options

# Re-serializing these formats can discard structure even with normal settings.
STRUCTURED_COPY_DEFAULTS = {"pdf", "xlsx", "ods", "docx", "odt", "epub", "rtf", "html", "md"}


def copies_original(source_format, target, route, options):
    return route == COPY_ROUTE or (
        source_format == target and (
            options.copy or (options == DEFAULTS and
                             (target in STRUCTURED_COPY_DEFAULTS or route.engine == "text"))
        )
    )


class Cancelled(Exception):
    pass


@dataclass(frozen=True)
class Input:
    name: str
    path: Path | None = None
    payload: bytes | None = field(default=None, repr=False)

    @classmethod
    def file(cls, path):
        path = Path(path).expanduser().absolute()
        return cls(path.name, path)

    @property
    def label(self):
        return str(self.path) if self.path else self.name

    def format(self):
        return detect_source(self.path) if self.path else source_format(Path(self.name))

    def size(self):
        if self.path is None:
            return len(self.payload) if self.payload is not None else None
        try:
            return self.path.stat().st_size
        except OSError:
            return None


@dataclass(frozen=True)
class Request:
    source: Input
    target: str
    options: Options = field(default_factory=Options)
    from_format: str | None = None
    output: Path | None = None


@dataclass
class Planned:
    request: Request
    source_format: str = ""
    target: str = ""
    route: object = None
    output: Path | None = None
    error: str | None = None

    def report(self):
        original_size = self.request.source.size()
        return {
            "input": self.request.source.label,
            "source_bytes": original_size,
            **({"estimated_bytes": original_size} if not self.error and self.route == COPY_ROUTE else {}),
            "from": self.source_format,
            "to": self.target,
            "output": str(self.output) if self.output else None,
            "engine": self.route.engine if self.route else None,
            "note": self.route.note if self.route else None,
            **({"warning": self.route.warning} if self.route and self.route.warning else {}),
            "status": "blocked" if self.error else "ready",
            **({"error": self.error} if self.error else {}),
        }


def path_key(path):
    return os.path.normcase(str(path.resolve()))


def occupied(path):
    return os.path.lexists(path)


def scan_inputs(paths, recursive=False, *, include_all=False, matching_extension=None):
    seen = set()
    for raw in paths:
        path = Path(raw).expanduser().absolute()
        if path.is_dir():
            entries = []
            for root, folders, files in os.walk(path, onerror=lambda error: (_ for _ in ()).throw(error)):
                folders[:] = sorted(name for name in folders if name.casefold() != "converted"
                                    and not name.startswith(".file-convert-")
                                    and not Path(root, name).is_symlink()
                                    and not getattr(Path(root, name), "is_junction", lambda: False)()
                                    ) if recursive else []
                entries.extend(Path(root, name) for name in sorted(files)
                               if include_all or source_format(Path(name)) in FORMATS
                               or normalize(Path(name).suffix) == matching_extension)
            if not entries:
                raise ValueError(f"No matching files found in {path}.")
        else:
            entries = [path]
        for entry in entries:
            key = path_key(entry)
            if key not in seen:
                seen.add(key)
                yield Input.file(entry)


def plan(requests, engines, output_dir=None, *, clipboard_dir=None):
    requests = list(requests)
    protected = {path_key(req.source.path) for req in requests if req.source.path}
    explicit = {}
    for req in requests:
        if req.output is not None:
            key = path_key(req.output)
            explicit[key] = explicit.get(key, 0) + 1
    reserved = set(explicit)
    for req in requests:
        item = Planned(req)
        try:
            requested = normalize(req.target)
            if req.source.path and not req.source.path.is_file():
                raise ValueError("Input is missing or is not a regular file.")
            if req.source.path is None and req.source.payload is None:
                raise ValueError("No input data.")
            item.source_format = normalize(req.from_format) if req.from_format else req.source.format()
            original_suffix = Path(req.source.name).suffix
            # The physical extension and detected format can differ (e.g. TypeScript).
            preserve_extension = requested == SAME or (
                requested == normalize(original_suffix) and item.source_format == "ts-code"
            )
            item.target = item.source_format if preserve_extension else requested
            same_format = item.target == item.source_format
            if not preserve_extension and item.target not in FORMATS and normalize(original_suffix) != item.target:
                raise ValueError("An unrecognized extension is only available as same-format output.")
            if not preserve_extension and not item.target:
                raise ValueError("Use --to same for an extensionless file.")
            if req.options.copy and not same_format:
                raise ValueError("Copy unchanged requires the same input and output format.")
            extension = original_suffix if preserve_extension else f".{item.target}"
            force_exact_copy = preserve_extension and original_suffix.lower() in EXACT_COPY_EXTENSIONS
            item.route = COPY_ROUTE if req.options.copy or force_exact_copy else route_for(
                item.source_format, item.target
            )
            if item.route is None:
                raise ValueError(f"No conversion from {original_suffix or '(no extension)'} to .{item.target}.")
            if reason := engines.unavailable(item.route, item.source_format, item.target, req.options):
                if same_format and req.options == DEFAULTS:
                    item.route = COPY_ROUTE
                else:
                    raise ValueError(reason)
            validate_options(item.source_format, item.target, item.route, req.options)
            if copies_original(item.source_format, item.target, item.route, req.options):
                item.route = COPY_ROUTE
            if req.output is not None:
                dest = req.output.expanduser().absolute()
                item.output = dest
                key = path_key(dest)
                if preserve_extension:
                    matches = dest.suffix.lower() == original_suffix.lower()
                else:
                    matches = normalize(dest.suffix) == item.target
                if not matches:
                    raise ValueError(f"The output extension must match {extension or '(no extension)'}.")
                if key in protected:
                    raise ValueError("The output would replace a batch input.")
                if explicit[key] > 1:
                    raise ValueError("More than one item names this exact output.")
                if occupied(dest):
                    raise ValueError("The requested output already exists.")
            else:
                base = output_dir or (req.source.path.parent / "Converted" if req.source.path
                                      else clipboard_dir or Path.cwd() / "Converted")
                base = Path(base).expanduser().absolute()
                stem = Path(req.source.name).stem
                dest = base / f"{stem}{extension}"
                counter = 2
                while path_key(dest) in reserved or path_key(dest) in protected or occupied(dest):
                    dest = base / f"{stem} ({counter}){extension}"
                    counter += 1
                item.output = dest
                reserved.add(path_key(dest))
            if next((parent for parent in item.output.parents
                     if occupied(parent) and not parent.is_dir()), None) is not None:
                raise ValueError("An output folder component is occupied by a file.")
        except (OSError, ValueError, LookupError, RuntimeError) as exc:
            item.error = str(exc)
        yield item


def stop_process(child):
    if child.poll() is not None:
        return
    if os.name == "nt":
        # A PATH entry can be a wrapper (such as a Chocolatey shim).
        # Terminate the owned wrapper and its encoder together.
        taskkill = Path(os.environ.get("SystemRoot", "C:/Windows")) / "System32" / "taskkill.exe"
        try:
            subprocess.run([str(taskkill), "/PID", str(child.pid), "/T", "/F"],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           creationflags=subprocess.CREATE_NO_WINDOW, timeout=6)
        except (OSError, subprocess.TimeoutExpired):
            pass
    if child.poll() is None:
        child.kill()


class ProcessRunner:
    def __init__(self, cancel):
        self.cancel = cancel

    def check(self):
        if self.cancel.is_set():
            raise Cancelled()

    def __call__(self, args, *, cwd=None):
        self.check()
        with subprocess.Popen(args, cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, encoding="utf-8", errors="replace",
                              creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)) as child:
            try:
                while True:
                    try:
                        stdout, stderr = child.communicate(timeout=.2)
                        break
                    except subprocess.TimeoutExpired:
                        self.check()
            except BaseException:
                stop_process(child)
                child.communicate()
                raise
        self.check()
        if child.returncode:
            message = stderr.strip() or stdout.strip()
            raise ValueError(message[-2200:] or f"{Path(args[0]).name} exited with code {child.returncode}.")
        return subprocess.CompletedProcess(args, child.returncode, stdout, stderr)


def publish(staged, output):
    # Windows rename is atomic and fails if the destination exists. The POSIX
    # hard link has the same no-clobber behavior, unlike os.rename on POSIX.
    if os.name == "nt":
        staged.rename(output)
    else:
        os.link(staged, output)


def execute_one(item, engines, run, media_slot, heavy_slot):
    from .data import convert_data
    from .media import convert_media
    from .render import convert_document, convert_image, convert_pdf, convert_text

    run.check()
    item.output.parent.mkdir(parents=True, exist_ok=True)
    if occupied(item.output):
        raise FileExistsError(f"Output appeared after planning: {item.output}")
    with TemporaryDirectory(prefix=".file-convert-", dir=item.output.parent) as folder:
        stage = Path(folder)
        source = item.request.source.path
        target = item.target
        source_format = item.source_format
        opts = item.request.options
        engine = item.route.engine
        if source is None:
            source = stage / ("input." + source_format if source_format in FORMATS else "input")
            source.write_bytes(item.request.source.payload)
        staged = stage / ("result" if engine == "copy" else "result." + target)
        details = {}
        if engine == "copy":
            with source.open("rb") as reader, staged.open("wb") as writer:
                while chunk := reader.read(1024 * 1024):
                    run.check()
                    writer.write(chunk)
        elif engine == "media":
            with media_slot:
                run.check()
                details = convert_media(source, staged, source_format, target, opts, run, engines)
        elif engine == "image":
            with heavy_slot:
                run.check()
                details = convert_image(source, staged, source_format, target, opts)
        elif engine == "pdf":
            details = convert_pdf(source, staged, target, opts, run.check)
        elif engine == "data":
            with heavy_slot:
                run.check()
                convert_data(source, staged, source_format, target, opts)
        elif engine == "text":
            convert_text(source, staged, target, opts, run.check, item.request.source.name)
        else:
            details = convert_document(source, staged, source_format, target, opts, run,
                                       engines.pandoc, item.request.source.name)
        run.check()
        size = staged.stat().st_size
        if size == 0 and engine != "copy" and target not in {"txt", "jsonl"}:
            raise ValueError("The engine produced an empty file.")
        publish(staged, item.output)
    return {"bytes": size, **details}


def execute(items, engines: Engines, *, jobs=2, cancel=None, progress=None):
    if not 1 <= jobs <= 8:
        raise ValueError("Jobs must be between 1 and 8.")
    cancel = cancel if cancel is not None else Event()
    run = ProcessRunner(cancel)
    media = Semaphore(1)
    heavy = Semaphore(2)
    reports = [item.report() for item in items]

    def worker(index, item):
        if progress and not cancel.is_set():
            progress(index, {"status": "running"})
        try:
            return {"status": "converted", **execute_one(item, engines, run, media, heavy)}
        except Cancelled:
            return {"status": "canceled"}
        except Exception as exc:
            return {"status": "failed", "error": str(exc) or type(exc).__name__}

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = {pool.submit(worker, index, item): index
                   for index, item in enumerate(items) if not item.error}
        try:
            for future in as_completed(futures):
                index = futures[future]
                reports[index].update(future.result())
                if progress:
                    progress(index, reports[index])
        except KeyboardInterrupt:
            cancel.set()
            raise
    return reports

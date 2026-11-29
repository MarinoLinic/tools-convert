"""Command-line interface and machine-readable contract."""

import argparse
from dataclasses import replace
import json
from pathlib import Path
import sys

from . import __version__
from .core import Input, Options, Request, execute, plan, scan_inputs
from .data import parse_json
from .formats import COPY_ROUTE, SAME, Engines, Format, FORMATS, OUTPUTS, normalize, route_for
from .options import DEFAULTS, FIELDS, OPTION_NAMES, option_fields


MAX_STDIN = 16 * 1024 * 1024


class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise ValueError(message)


def parser():
    root = Parser(prog="file-convert", description="Convert local files in batches.")
    root.add_argument("--version", action="version", version=__version__)
    root.add_argument("--print-json", action="store_true", help="Emit a single JSON result on stdout.")
    commands = root.add_subparsers(dest="command", required=True)
    commands.add_parser("doctor", help="Locate installed engines and packages.")
    formats = commands.add_parser("formats", help="Find supported output formats.")
    formats.add_argument("--from", dest="source_type", metavar="EXT")
    formats.add_argument("--search", default="", metavar="TEXT")
    gui = commands.add_parser("gui", help="Open the Windows interface.")
    gui.add_argument("paths", nargs="*")
    for name, help_text in [("plan", "Check compatibility and preview outputs without writing."),
                            ("convert", "Run a batch and report each result.")]:
        cmd = commands.add_parser(name, help=help_text)
        cmd.add_argument("paths", nargs="*", help="Files or folders. Quote paths with spaces.")
        cmd.add_argument("--to", metavar="EXT", help="Output extension, or 'same' to keep each input extension.")
        cmd.add_argument("--from", dest="source_type", metavar="EXT", help="Override the input format.")
        cmd.add_argument("--manifest", type=Path, metavar="JSON", help="Read a batch with per-file targets and options.")
        cmd.add_argument("--stdin", action="store_true", help="Read up to 16 MiB from stdin. Requires --from.")
        cmd.add_argument("--name", help="Output basename for stdin, without an extension.")
        locations = cmd.add_mutually_exclusive_group()
        locations.add_argument("--output-dir", type=Path, metavar="DIR")
        locations.add_argument("-o", "--output", type=Path, metavar="FILE", help="Exact output for one input.")
        cmd.add_argument("--recursive", action="store_true", help="Include subfolders of input directories.")
        cmd.add_argument("--jobs", type=int, choices=range(1, 9), default=2, metavar="1-8")
        for key in OPTION_NAMES:
            setting = FIELDS[key]
            name = "--" + key.replace("_", "-")
            if setting.kind == "toggle":
                cmd.add_argument(name, action="store_true", help=setting.label)
            else:
                kind = {"integer": int, "number": float}.get(setting.kind, str)
                cmd.add_argument(name, type=kind, default=getattr(DEFAULTS, key), help=setting.label)
    return root


def read_manifest(path, options):
    path = path.expanduser().absolute()
    value = parse_json(path.read_text(encoding="utf-8-sig"))
    if not isinstance(value, dict) or value.keys() != {"version", "items"} or value["version"] != 1:
        raise ValueError('Manifest must contain "version": 1 and an "items" array.')
    if not isinstance(value["items"], list) or not value["items"]:
        raise ValueError("The manifest must contain at least one item.")
    for index, item in enumerate(value["items"], 1):
        allowed = {"input", "to", "from", "output", *OPTION_NAMES}
        if not isinstance(item, dict) or item.keys() - allowed or not {"input", "to"} <= item.keys():
            raise ValueError(f"Manifest item {index} needs input and to. Review the allowed keys in README.md.")
        for key in {"input", "to", "from", "output"} & item.keys():
            if not isinstance(item[key], str) or not item[key].strip():
                raise ValueError(f"Manifest item {index} needs a nonempty string for {key}.")
        source = Input.file(path.parent / Path(item["input"]).expanduser())
        out = path.parent / Path(item["output"]).expanduser() if "output" in item else None
        opts = replace(options, **{key: item[key] for key in OPTION_NAMES if key in item})
        yield Request(source, item["to"], opts, item.get("from"), out)


def requests_for(args):
    options = Options(**{key: getattr(args, key) for key in OPTION_NAMES})
    if args.manifest:
        if args.paths or args.stdin or args.to or args.source_type or args.output or args.name or args.recursive:
            raise ValueError("With --manifest, specify inputs and targets in the manifest.")
        return list(read_manifest(args.manifest, options))
    if bool(args.paths) == args.stdin:
        raise ValueError("Supply paths, --stdin, or --manifest.")
    if not args.to:
        raise ValueError("Specify a target with --to.")
    if args.stdin:
        if not args.source_type:
            raise ValueError("--stdin requires --from.")
        name = args.name or "stdin"
        if name in (".", "..") or any(char in name for char in '/\\<>:"|?*\0') or name[-1] in ". ":
            raise ValueError("--name must be a valid filename without folder components.")
        payload = sys.stdin.buffer.read(MAX_STDIN + 1) if args.command == "convert" else b""
        if len(payload) > MAX_STDIN:
            raise ValueError("--stdin exceeds 16 MiB. Save the input to a file.")
        extension = normalize(args.source_type)
        if any(char in extension for char in '/\\<>:"|?*\0'):
            raise ValueError("--from must be a format name.")
        inputs = [Input(f"{name}.{extension}", payload=payload)]
    else:
        if args.name:
            raise ValueError("--name only applies to --stdin.")
        target = normalize(args.to)
        inputs = list(scan_inputs(args.paths, args.recursive, include_all=target == SAME,
                                  matching_extension=target))
    if args.output and len(inputs) != 1:
        raise ValueError("Use --output-dir for multiple inputs.")
    return [Request(item, args.to, options, args.source_type, args.output) for item in inputs]


def list_formats(engines, source, query):
    source = normalize(source) if source else None
    query = query.lower().strip().lstrip(".")
    results = []
    outputs = OUTPUTS
    if source is not None and source not in {fmt.ext for fmt in OUTPUTS}:
        outputs += (FORMATS.get(source) or Format(source, f".{source} file", "Other"),)
    for fmt in outputs:
        if query and query not in " ".join((fmt.ext, fmt.name.lower(), fmt.category.lower(), *fmt.aliases)):
            continue
        routes = [(ext, route) for ext in ((source,) if source else FORMATS)
                  if (route := route_for(ext, fmt.ext))]
        if not routes:
            continue
        availability = [(ext, engines.unavailable(route, ext, fmt.ext)) for ext, route in routes]
        if source == fmt.ext and availability[0][1]:
            routes = [(source, COPY_ROUTE)]
            availability = [(source, None)]
        usable = [ext for ext, reason in availability if not reason]
        row = {"extension": fmt.ext, "aliases": fmt.aliases, "name": fmt.name,
               "category": fmt.category, "available": bool(usable)}
        if source:
            route = routes[0][1]
            if route.warning:
                row["warning"] = route.warning
            row.update(engine=route.engine, note=route.note, unavailable_reason=availability[0][1],
                       options={key: setting.describe(key, fmt.ext) for key, setting in
                                option_fields(source, fmt.ext, route, engines).items()})
        else:
            row.update(available_from=usable)
        results.append(row)
    return results


def print_human(result):
    if error := result.get("error"):
        print(error, file=sys.stderr)
    for item in result.get("results", []):
        print(f"{item['status']:>9}  {item['input']}" +
              (f" → {item['output']}" if item.get("output") else ""))
        if error := item.get("error"):
            print(" " * 11 + error)
    for item in result.get("formats", []):
        print(f".{item['extension']:<6} {item['name']}" +
              ("  (engine unavailable)" if not item["available"] else ""))
    if "engines" in result:
        for name, value in result["engines"].items():
            if isinstance(value, dict):
                for package, installed in value.items():
                    print(f"{package}: {'installed' if installed else 'missing'}")
            else:
                print(f"{name}: {value or 'missing'}")


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if "--" in argv:
        split = argv.index("--")
    else:
        split = len(argv)
    machine = "--print-json" in argv[:split]
    argv = [argument for argument in argv[:split] if argument != "--print-json"] + argv[split:]
    result = {"schema_version": 1}
    code = 0
    try:
        args = parser().parse_args(argv)
        result["command"] = args.command
        engines = Engines()
        if args.command == "doctor":
            result["engines"] = engines.describe()
        elif args.command == "formats":
            result["formats"] = list_formats(engines, args.source_type, args.search)
        elif args.command == "gui":
            from .gui import open_app
            return open_app(args.paths)
        else:
            items = list(plan(requests_for(args), engines, args.output_dir))
            reports = (execute(items, engines, jobs=args.jobs) if args.command == "convert"
                       else [item.report() for item in items])
            expected = "converted" if args.command == "convert" else "ready"
            if not all(item["status"] == expected for item in reports):
                code = 1
            result["results"] = reports
    except (OSError, ValueError, LookupError, RuntimeError) as exc:
        result["error"] = str(exc)
        code = 2
    except KeyboardInterrupt:
        result["error"] = "Canceled. Previously completed outputs are preserved."
        code = 130

    result.update(ok=code == 0, exit_code=code)
    if machine:
        print(json.dumps(result, ensure_ascii=False, allow_nan=False))
    else:
        print_human(result)
    return code

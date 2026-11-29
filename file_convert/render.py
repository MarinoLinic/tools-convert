"""Image, PDF, document and literal-text conversions."""

from contextlib import closing
import html
from io import BytesIO
import os
import re
from pathlib import Path
from threading import Lock
import textwrap
import warnings

from .formats import PANDOC_FORMATS


PDF_LOCK = Lock()
FONT_LOCK = Lock()
IMAGE_TYPES = {"png": "PNG", "jpg": "JPEG", "webp": "WEBP", "avif": "AVIF",
               "heic": "HEIF", "tiff": "TIFF", "bmp": "BMP", "gif": "GIF",
               "ico": "ICO", "pdf": "PDF"}


def flatten(image):
    from PIL import Image
    if image.mode in ("RGB", "L") and "transparency" not in image.info:
        return image.convert("RGB")
    rgba = image.convert("RGBA")
    base = Image.new("RGB", rgba.size, "white")
    base.paste(rgba, mask=rgba.getchannel("A"))
    return base


def resize_image(image, width, height):
    from PIL import Image

    scale = min(size / original for size, original in zip((width, height), image.size) if size)
    size = tuple(max(1, round(axis * scale)) for axis in image.size)
    if size[0] * size[1] > 67_108_864 or max(size) > 8192:
        raise ValueError("The scaled image exceeds 8,192 pixels on one side. Set both dimensions to fit a smaller box.")
    if image.mode in ("P", "1"):
        image = image.convert("RGBA" if "transparency" in image.info else "RGB")
    return image.resize(size, Image.Resampling.LANCZOS)


def save_image(image, destination, target, options):
    profile = image.info.get("icc_profile") if options.icc_profile else None
    if options.width or options.height:
        image = resize_image(image, options.width, options.height)
    kwargs = {"icc_profile": profile} if profile else {}
    if target == "jpg":
        kwargs.update(progressive=options.progressive, optimize=options.optimize)
    if options.subsampling:
        kwargs["subsampling"] = options.subsampling
    if target == "webp":
        kwargs["lossless"] = options.lossless
        if options.alpha_quality is not None:
            kwargs["alpha_quality"] = options.alpha_quality
    if options.compression is not None:
        if target == "avif":
            kwargs["speed"] = 10 - options.compression
        else:
            key = "compress_level" if target == "png" else "method"
            kwargs[key] = options.compression
    if target in ("jpg", "webp", "avif", "heic", "pdf"):
        kwargs["quality"] = options.quality
    if target in ("jpg", "bmp", "pdf", "ico"):
        if target == "ico":
            image = image.convert("RGBA")
            icon_size = int(options.icon_size or 256)
            image.thumbnail((icon_size, icon_size))
            # Pad to a square for the ICO directory entry.
            from PIL import Image
            square = Image.new("RGBA", (icon_size, icon_size))
            square.paste(image, ((icon_size - image.width) // 2, (icon_size - image.height) // 2))
            image = square
            if options.icon_size:
                kwargs["sizes"] = [(icon_size, icon_size)]
        else:
            image = flatten(image)
    elif image.mode not in ("RGB", "RGBA", "L", "LA", "P", "1", "I;16", "I"):
        image = image.convert("RGB")
    if target == "pdf":
        kwargs["resolution"] = options.dpi
    if target == "tiff":
        kwargs["compression"] = {"deflate": "tiff_deflate", "lzw": "tiff_lzw", "none": "raw"}[
            options.tiff_compression or "deflate"
        ]
    if target in ("avif", "heic", "webp") and image.mode not in ("RGB", "RGBA"):
        image = image.convert("RGBA" if "A" in image.getbands() or "transparency" in image.info else "RGB")
    if target == "gif" and options.gif_colors:
        from PIL import Image
        image = image.convert("RGBA").quantize(colors=options.gif_colors, method=Image.Quantize.FASTOCTREE)
    image.save(destination, format=IMAGE_TYPES[target], **kwargs)
    return {"width": image.width, "height": image.height}


def svg_bytes(source):
    from defusedxml.ElementTree import parse
    from resvg_py import svg_to_bytes

    root = parse(source).getroot()
    for element in root.iter():
        for attribute, value in element.attrib.items():
            if attribute.split("}")[-1] == "href" and not value.startswith(("#", "data:image/")):
                raise ValueError("This SVG references an external resource. Embed the resource first.")
    dimensions = []
    for axis in ("width", "height"):
        value = re.fullmatch(r"([0-9]+(?:\.[0-9]+)?)(?:px)?", root.get(axis, "").strip())
        if value:
            dimensions.append(float(value[1]))
    if len(dimensions) != 2:
        viewbox = re.split(r"[ ,]+", root.get("viewBox", "").strip())
        dimensions = [float(value) for value in viewbox[2:]] if len(viewbox) == 4 else [1024, 1024]
    if not all(value > 0 for value in dimensions):
        raise ValueError("The SVG has invalid dimensions.")
    scale = min(1, 2048 / max(dimensions))
    width, height = (max(1, round(value * scale)) for value in dimensions)
    return svg_to_bytes(svg_string=source.read_text(encoding="utf-8-sig"), width=width, height=height)


def convert_image(source, destination, fmt, target, options):
    from PIL import Image, ImageOps

    if "heic" in (fmt, target):
        from pillow_heif import register_heif_opener
        register_heif_opener()
    if fmt == "svg" and options.page != 1:
        raise ValueError("SVG has one page.")
    with warnings.catch_warnings():
        warnings.simplefilter("error", Image.DecompressionBombWarning)
        contents = BytesIO(svg_bytes(source)) if fmt == "svg" else source
        with Image.open(contents) as image:
            count = getattr(image, "n_frames", 1)
            if options.page > count:
                raise ValueError(f"Page or frame {options.page} exceeds the source count of {count}.")
            image.seek(options.page - 1)
            oriented = ImageOps.exif_transpose(image)
            dimensions = save_image(oriented, destination, target, options)
    return {"source_pages_or_frames": count, "page_or_frame": options.page, **dimensions}


def convert_pdf(source, destination, target, options, check):
    import pypdfium2 as pdfium

    # PDFium requires caller-side serialization, even for unrelated documents.
    with PDF_LOCK, closing(pdfium.PdfDocument(source)) as document:
        count = len(document)
        if target == "pdf":
            version = int(options.pdf_version.replace(".", "")) if options.pdf_version else None
            if not options.pdf_pages:
                document.save(destination, version=version)
                return {"source_pages": count, "output_pages": count}
            spec = re.sub(r"\s+", "", options.pdf_pages)
            if len(spec) > 4096 or not re.fullmatch(r"[1-9][0-9]{0,5}(?:-[1-9][0-9]{0,5})?"
                                                   r"(?:,[1-9][0-9]{0,5}(?:-[1-9][0-9]{0,5})?)*", spec):
                raise ValueError("Enter PDF pages such as 1,3-5.")
            total = 0
            for item in spec.split(","):
                first, _, last = item.partition("-")
                start, end = int(first), int(last or first)
                if not start <= end <= count:
                    raise ValueError(f"Page selection must be within 1–{count}.")
                total += end - start + 1
            if total > 100_000:
                raise ValueError("The PDF selection exceeds 100,000 pages.")
            with closing(pdfium.PdfDocument.new()) as output:
                output.import_pages(document, pages=spec)
                output.save(destination, version=version)
                return {"source_pages": count, "output_pages": len(output)}
        if target == "txt":
            found_text = False
            with destination.open("w", encoding=options.output_encoding or "utf-8",
                                  newline=options.newline()) as output:
                for index in range(count):
                    check()
                    with closing(document[index]) as page, closing(page.get_textpage()) as text_page:
                        value = text_page.get_text_bounded().replace("\r\n", "\n")
                        if index:
                            output.write("\n\n")
                        output.write(value)
                        found_text |= bool(value.strip())
            if not found_text:
                raise ValueError("The PDF has no selectable text. Run OCR before extracting text.")
            return {"source_pages": count}
        if options.page > count:
            raise ValueError(f"Page {options.page} exceeds the source count of {count}.")
        with closing(document[options.page - 1]) as page:
            scale = options.dpi / 72
            width, height = page.get_size()
            if width * scale * height * scale > 40_000_000:
                raise ValueError("The page exceeds 40 megapixels at this DPI. Lower the DPI.")
            with closing(page.render(scale=scale)) as bitmap:
                dimensions = save_image(bitmap.to_pil(), destination, target, options)
        return {"source_pages": count, "page": options.page, "dpi": options.dpi, **dimensions}


def text_pdf(lines, destination, title, check, options):
    from reportlab.lib.pagesizes import A4, LETTER, LEGAL, landscape
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.ttfonts import TTFont
    from reportlab.pdfgen.canvas import Canvas
    import reportlab

    font = Path(os.environ.get("WINDIR", "C:/Windows")) / "Fonts" / "consola.ttf"
    if not font.is_file():
        font = Path(reportlab.__file__).parent / "fonts" / "VeraMono.ttf"
    if not font.is_file():
        font = Path(reportlab.__file__).parent / "fonts" / "Vera.ttf"
    font_name = "FileConvertText"
    with FONT_LOCK:
        if font_name not in pdfmetrics.getRegisteredFontNames():
            pdfmetrics.registerFont(TTFont(font_name, str(font)))

    pagesize = {"a4": A4, "letter": LETTER, "legal": LEGAL}[options.paper_size or "a4"]
    if options.landscape:
        pagesize = landscape(pagesize)
    canvas = Canvas(str(destination), pagesize=pagesize, pageCompression=1)
    canvas.setTitle(options.title or title)
    width, height = pagesize
    margin, size = options.pdf_margin or 44, options.pdf_font_size or 10
    leading = size * 1.4
    columns = int((width - 2 * margin) / pdfmetrics.stringWidth("M", font_name, size))
    wrapper = textwrap.TextWrapper(width=columns, expand_tabs=False, replace_whitespace=False,
                                   drop_whitespace=False, break_on_hyphens=False)
    top = height - margin
    y = top
    has_lines = False
    canvas.setFont(font_name, size)
    font_data = pdfmetrics.getFont(font_name).face.charToGlyph
    for line in lines:
        check()
        normal = line.rstrip("\r\n").expandtabs(4)
        for part in wrapper.wrap(normal) or [""]:
            if y < margin:
                canvas.showPage()
                canvas.setFont(font_name, size)
                y = top
            if any(ord(character) not in font_data for character in part):
                raise ValueError("The PDF font lacks a character from this file. Export to HTML or DOCX instead.")
            canvas.drawString(margin, y, part)
            has_lines = True
            y -= leading
    if not has_lines:
        canvas.showPage()
    canvas.save()


def convert_text(source, destination, target, options, check, name):
    with source.open(encoding=options.encoding, newline=None if options.line_ending else "") as handle:
        if target == "pdf":
            text_pdf(handle, destination, name, check, options)
            return
        with destination.open("w", encoding=options.output_encoding or "utf-8",
                              newline=options.newline("")) as output:
            if target == "html" and options.html_fragment:
                output.write("<pre>")
            elif target == "html":
                title = html.escape(options.title or name)
                output.write(f'<!doctype html>\n<html lang="en"><meta charset="utf-8">'
                             f'<title>{title}</title><style>body{{margin:2em}}'
                             'pre{white-space:pre-wrap;overflow-wrap:anywhere}</style>'
                             '<body><pre>\n')
            for line in handle:
                check()
                output.write(html.escape(line) if target == "html" else line)
            if target == "html":
                output.write("</pre>\n" if options.html_fragment else "</pre></body></html>\n")


def literal_pandoc(source, encoding):
    import json

    body = source.read_text(encoding=encoding)
    blocks = [{"t": "CodeBlock", "c": [["", [], []], body]}]
    return json.dumps({"pandoc-api-version": [1, 23, 1], "meta": {}, "blocks": blocks},
                      ensure_ascii=False)


def convert_document(source, destination, fmt, target, options, run, pandoc, name):
    stage = destination.parent
    input_format = PANDOC_FORMATS.get(fmt, "json")
    if fmt == "txt":
        staged = stage / "literal.json"
        staged.write_text(literal_pandoc(source, options.encoding), encoding="utf-8")
        source = staged
    elif fmt in {"md", "rtf", "html", "ipynb"} and options.encoding != "utf-8-sig":
        staged = stage / ("document-input." + fmt)
        staged.write_text(source.read_text(encoding=options.encoding), encoding="utf-8")
        source = staged
    if fmt == "md":
        input_format += "-raw_html-raw_tex"
    output_format = "plain" if target in ("txt", "pdf") else PANDOC_FORMATS[target]
    reencode = target == "txt" and options.output_encoding
    product = stage / "document-text.txt" if target == "pdf" or reencode else destination
    wrap = "auto" if options.wrap_columns else "none"
    args = [pandoc, "--sandbox", f"--from={input_format}", f"--to={output_format}",
            f"--wrap={wrap}", "--output", str(product), str(source)]
    if options.wrap_columns:
        args += [f"--columns={options.wrap_columns}"]
    if options.line_ending:
        args += [f"--eol={options.line_ending}"]
    if target == "rtf" or (target == "html" and not options.html_fragment):
        args += ["--standalone"]
    if target == "html" and not options.html_fragment:
        args += ["--metadata", f"pagetitle={options.title or Path(name).stem}"]
    if target == "epub" or (target in ("docx", "odt") and options.title):
        args += ["--metadata", f"title={options.title or Path(name).stem}"]
    if options.toc_depth:
        args += ["--toc", f"--toc-depth={options.toc_depth}"]
    if options.chapter_level:
        args += [f"--split-level={options.chapter_level}"]
    output = run(args, cwd=stage)
    if target == "pdf":
        with product.open(encoding="utf-8") as handle:
            text_pdf(handle, destination, name, run.check, options)
    elif reencode:
        with product.open(encoding="utf-8", newline="") as incoming, destination.open(
                "w", encoding=options.output_encoding, newline="") as outgoing:
            for line in incoming:
                run.check()
                outgoing.write(line)
    return {"engine_messages": output.stderr.strip()} if output.stderr.strip() else {}

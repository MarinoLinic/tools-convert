"""Structured documents and value-only table exports."""

from contextlib import contextmanager
import csv
from datetime import date, datetime, time, timedelta
from itertools import chain
import json
import math
from pathlib import Path


DELIMITERS = {"csv": ",", "tsv": "\t"}
WORKBOOKS = {"xlsx", "xls", "xlsb", "ods"}
STRUCTURED = {"json", "jsonl", "yaml"}


def unique_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"Duplicate key: {key!r}")
        result[key] = value
    return result


def reject_constant(value):
    raise ValueError(f"{value} is not a finite JSON number.")


def parse_json(text):
    return json.loads(text, object_pairs_hook=unique_keys, parse_constant=reject_constant)


def load_yaml(handle):
    import yaml

    class UniqueLoader(yaml.SafeLoader):
        def construct_mapping(self, node, deep=False):
            self.flatten_mapping(node)
            pairs = self.construct_pairs(node, deep=deep)
            if any(not isinstance(key, str) for key, _ in pairs):
                raise ValueError("Use string keys when converting a YAML mapping.")
            return unique_keys(pairs)

    return yaml.load(handle, Loader=UniqueLoader)


def normalize_values(value):
    if isinstance(value, (date, datetime, time)):
        return value.isoformat()
    if isinstance(value, timedelta):
        return str(value)
    if isinstance(value, float) and not math.isfinite(value):
        raise ValueError("Non-finite numbers cannot be exported.")
    if value is None or isinstance(value, (bool, str, int, float)):
        return value
    if isinstance(value, list):
        return [normalize_values(item) for item in value]
    if isinstance(value, dict):
        if any(not isinstance(key, str) for key in value):
            raise ValueError("Object keys must be strings.")
        return {key: normalize_values(item) for key, item in value.items()}
    raise ValueError(f"Unsupported value type: {type(value).__name__}.")


def select_sheet(names, selector):
    if selector is None:
        if len(names) != 1:
            raise ValueError("Choose a worksheet with --sheet. Available sheets: " + ", ".join(names))
        return names[0]
    if selector in names:
        return selector
    if selector.isdecimal() and 1 <= int(selector) <= len(names):
        return names[int(selector) - 1]
    raise ValueError(f"Worksheet {selector!r} not found. Available sheets: " + ", ".join(names))


@contextmanager
def workbook_rows(source, fmt, encoding, sheet, input_delimiter=None):
    if fmt in DELIMITERS:
        with source.open(encoding=encoding, newline="") as handle:
            yield csv.reader(handle, delimiter=delimiter_for(fmt, input_delimiter), strict=True)
    elif fmt == "xlsx":
        from openpyxl import load_workbook
        book = load_workbook(source, read_only=True, data_only=True, keep_links=False)
        try:
            page = book[select_sheet(book.sheetnames, sheet)]
            page.reset_dimensions()
            yield page.values
        finally:
            book.close()
    else:
        from python_calamine import CalamineWorkbook
        with CalamineWorkbook.from_path(source) as book:
            page = book.get_sheet_by_name(select_sheet(book.sheet_names, sheet))
            yield page.iter_rows()


def column_names(row):
    names = ["" if value is None else str(value) for value in row]
    if not names or any(not name.strip() for name in names):
        raise ValueError("The first row must contain a name for each column.")
    if len(set(names)) != len(names):
        raise ValueError("Column names must be unique.")
    return names


def table_rows(rows, fmt):
    rows = iter(rows)
    first = next(rows, ())
    if fmt in WORKBOOKS:
        first = list(first)
        while first and first[-1] in (None, ""):
            first.pop()
    headers = column_names(first)
    yield headers
    for index, row in enumerate(rows, 2):
        if not row:
            continue
        if fmt in WORKBOOKS:
            if len(row) > len(headers) and any(v not in (None, "") for v in row[len(headers):]):
                raise ValueError(f"Row {index} contains data in a column without a header.")
            row = list(row[:len(headers)])
            row += [None] * (len(headers) - len(row))
        if len(row) != len(headers):
            raise ValueError(f"Row {index} has {len(row)} fields. Expected {len(headers)}.")
        yield [normalize_values(value) for value in row]


def read_json_lines(handle):
    for line_number, line in enumerate(handle, 1):
        if not line.strip():
            continue
        try:
            yield normalize_values(parse_json(line))
        except ValueError as exc:
            raise ValueError(f"JSON Lines line {line_number}: {exc}") from exc


def structured_rows(records):
    records = iter(records)
    first = next(records, None)
    if not isinstance(first, dict) or not first:
        raise ValueError("Table exports require a nonempty array or stream of objects.")
    keys = list(first)
    yield column_names(keys)
    for index, record in enumerate(chain([first], records), 1):
        if not isinstance(record, dict) or record.keys() != first.keys():
            raise ValueError(f"Record {index} must have the same fields as record 1.")
        row = [record[key] for key in keys]
        if any(isinstance(value, (dict, list)) for value in row):
            raise ValueError(f"Record {index} has a nested value. Table cells must be scalar.")
        yield row


def delimiter_for(fmt, value):
    return {"comma": ",", "tab": "\t", "semicolon": ";", "pipe": "|"}.get(value, DELIMITERS[fmt])


def dump_json(value, options, default_indent=None):
    indent = options.json_indent if options.json_indent is not None else default_indent
    return json.dumps(value, ensure_ascii=options.ascii_json, allow_nan=False,
                      indent=None if options.compact else indent,
                      separators=(",", ":") if options.compact else None)


def dump_yaml(value, handle, options):
    import yaml

    yaml.safe_dump(value, handle, allow_unicode=True, sort_keys=False,
                   indent=options.yaml_indent, default_flow_style=options.yaml_flow)


def write_values(destination, target, values, options):
    with destination.open("w", encoding="utf-8", newline=options.newline()) as handle:
        if target == "jsonl":
            for value in values:
                handle.write(dump_json(value, options) + "\n")
        elif target == "json":
            handle.write("[")
            padding = " " * (2 if options.json_indent is None else options.json_indent)
            boundary = "" if options.compact else "\n" + padding
            separator = boundary
            for value in values:
                handle.write(separator + dump_json(value, options).replace("\n", "\n" + padding))
                separator = "," + boundary
            handle.write("\n]\n" if boundary and separator != boundary else "]\n")
        else:
            dump_yaml(list(values), handle, options)


def xlsx_value(sheet, value):
    from openpyxl.cell import WriteOnlyCell
    if isinstance(value, int) and not isinstance(value, bool) and abs(value) >= 10**15:
        value = str(value)
    if isinstance(value, str):
        if len(value) > 32767:
            raise ValueError("Excel limits text cells to 32,767 characters.")
        cell = WriteOnlyCell(sheet, value=value)
        cell.data_type = "s"
        return cell
    return value


def write_xlsx(destination, rows, sheet_name="Data"):
    from openpyxl import Workbook
    from openpyxl.utils.exceptions import IllegalCharacterError

    workbook = Workbook(write_only=True)
    sheet = workbook.create_sheet(sheet_name)
    try:
        for index, row in enumerate(rows, 1):
            if index > 1_048_576 or len(row) > 16_384:
                raise ValueError("The table exceeds Excel's row or column limit.")
            sheet.append([xlsx_value(sheet, value) for value in row])
        workbook.save(destination)
    except Exception as exc:
        # openpyxl keeps a generated XML spool until a write-only sheet is saved.
        if sheet._writer is not None:
            if not sheet.closed:
                sheet.close()
            if Path(sheet._writer.out).exists():
                sheet._writer.cleanup()
        if isinstance(exc, IllegalCharacterError):
            raise ValueError("Excel cannot store one of the text control characters.") from exc
        raise
    finally:
        workbook.close()


def write_ods(destination, rows, sheet_name="Data"):
    from odf.opendocument import OpenDocumentSpreadsheet
    from odf.table import Table, TableCell, TableRow
    from odf.text import P

    book = OpenDocumentSpreadsheet()
    table = Table(name=sheet_name)
    for row in rows:
        line = TableRow()
        for value in row:
            if value is None:
                cell = TableCell()
            elif isinstance(value, bool):
                cell = TableCell(valuetype="boolean", booleanvalue=str(value).lower())
            elif isinstance(value, (int, float)) and abs(value) < 10**15:
                cell = TableCell(valuetype="float", value=str(value))
            else:
                cell = TableCell(valuetype="string")
                cell.addElement(P(text=str(value)))
            line.addElement(cell)
        table.addElement(line)
    book.spreadsheet.addElement(table)
    book.save(str(destination))


def write_table(destination, target, rows, options):
    if target == "xlsx":
        write_xlsx(destination, rows, options.sheet_name or "Data")
    elif target == "ods":
        write_ods(destination, rows, options.sheet_name or "Data")
    elif target in DELIMITERS:
        encoding = "utf-8-sig" if options.bom else options.output_encoding or "utf-8"
        with destination.open("w", encoding=encoding, newline="") as handle:
            csv.writer(handle, delimiter=delimiter_for(target, options.delimiter),
                       lineterminator=options.newline("\r\n")).writerows(rows)
    else:
        rows = iter(rows)
        headers = next(rows)
        write_values(destination, target, (dict(zip(headers, row, strict=True)) for row in rows), options)


def convert_data(source, destination, fmt, target, options):
    if fmt not in STRUCTURED:
        with workbook_rows(source, fmt, options.encoding, options.sheet, options.input_delimiter) as rows:
            write_table(destination, target, table_rows(rows, fmt), options)
        return
    with source.open(encoding=options.encoding) as handle:
        if fmt == "jsonl":
            records = read_json_lines(handle)
            if target in STRUCTURED:
                write_values(destination, target, records, options)
            else:
                write_table(destination, target, structured_rows(records), options)
            return
        value = normalize_values(parse_json(handle.read()) if fmt == "json" else load_yaml(handle))
        if target == "json":
            destination.write_text(dump_json(value, options, default_indent=2) + "\n",
                                   encoding="utf-8", newline=options.newline())
        elif target == "yaml":
            with destination.open("w", encoding="utf-8", newline=options.newline()) as output:
                dump_yaml(value, output, options)
        elif target == "jsonl":
            write_values(destination, target, value if isinstance(value, list) else [value], options)
        else:
            if not isinstance(value, list):
                raise ValueError("Table exports require an array of objects.")
            write_table(destination, target, structured_rows(value), options)

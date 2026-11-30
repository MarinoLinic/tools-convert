use crate::{Job, Options, registry, text};
use anyhow::{Context, Result, bail, ensure};
use calamine::{Data, Reader, Sheets, open_workbook};
use serde::Deserialize;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::{
    collections::HashSet,
    fmt,
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Cursor, Read, Write},
    path::Path,
};

struct UniqueValue(Value);

impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct UniqueVisitor;
        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = UniqueValue;
            fn expecting(&self, format: &mut fmt::Formatter<'_>) -> fmt::Result {
                format.write_str("a JSON value with unique keys")
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(value.into()))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(value.into()))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(value.into()))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> std::result::Result<Self::Value, E> {
                serde_json::Number::from_f64(value)
                    .map(|number| UniqueValue(number.into()))
                    .ok_or_else(|| E::custom("Non-finite number"))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(value.into()))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(UniqueValue(value)) = sequence.next_element()? {
                    values.push(value);
                }
                Ok(UniqueValue(Value::Array(values)))
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut source: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut values = Map::new();
                while let Some((key, UniqueValue(value))) =
                    source.next_entry::<String, UniqueValue>()?
                {
                    if values.contains_key(&key) {
                        return Err(de::Error::custom(format!("Duplicate key: {key}")));
                    }
                    values.insert(key, value);
                }
                Ok(UniqueValue(Value::Object(values)))
            }
        }
        deserializer.deserialize_any(UniqueVisitor)
    }
}

pub fn parse_json(source: &str) -> Result<Value> {
    Ok(serde_json::from_str::<UniqueValue>(source)?.0)
}

fn yaml_value(value: serde_yaml_ng::Value) -> Result<Value> {
    use serde_yaml_ng::Value as Yaml;
    Ok(match value {
        Yaml::Null => Value::Null,
        Yaml::Bool(value) => value.into(),
        Yaml::Number(value) => {
            if let Some(value) = value.as_u64() {
                value.into()
            } else if let Some(value) = value.as_i64() {
                value.into()
            } else {
                serde_json::Number::from_f64(value.as_f64().context("Invalid YAML number")?)
                    .context("Non-finite numbers cannot be exported.")?
                    .into()
            }
        }
        Yaml::String(value) => value.into(),
        Yaml::Sequence(items) => {
            Value::Array(items.into_iter().map(yaml_value).collect::<Result<_>>()?)
        }
        Yaml::Mapping(items) => {
            let mut map = Map::new();
            for (key, value) in items {
                let Yaml::String(key) = key else {
                    bail!("Use string keys when converting a YAML mapping.");
                };
                map.insert(key, yaml_value(value)?);
            }
            map.into()
        }
        Yaml::Tagged(_) => bail!("Tagged YAML values cannot be converted."),
    })
}

fn delimiter(target: &str, name: Option<&str>) -> u8 {
    match name {
        Some("comma") => b',',
        Some("tab") => b'\t',
        Some("semicolon") => b';',
        Some("pipe") => b'|',
        _ if target == "tsv" => b'\t',
        _ => b',',
    }
}

fn cell_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(value) => value.clone(),
        _ => value.to_string(),
    }
}

fn sheet_value(value: &Data) -> Result<Value> {
    Ok(match value {
        Data::Empty => Value::Null,
        Data::String(value) | Data::DateTimeIso(value) | Data::DurationIso(value) => {
            value.as_str().into()
        }
        Data::Int(value) => (*value).into(),
        Data::Float(value) => serde_json::Number::from_f64(*value)
            .context("Non-finite numbers cannot be exported.")?
            .into(),
        Data::Bool(value) => (*value).into(),
        Data::DateTime(value) if value.is_duration() => value
            .as_duration()
            .context("Unsupported workbook duration")?
            .to_string()
            .into(),
        Data::DateTime(value) => value
            .as_datetime()
            .context("Unsupported workbook date and time")?
            .format("%Y-%m-%dT%H:%M:%S%.f")
            .to_string()
            .into(),
        Data::Error(value) => value.to_string().into(),
    })
}

fn is_blank(value: &Value) -> bool {
    value.is_null() || value == ""
}

fn header_names(values: &[Value]) -> Result<Vec<String>> {
    let header: Vec<_> = values.iter().map(cell_string).collect();
    ensure!(
        !header.is_empty() && header.iter().all(|name| !name.trim().is_empty()),
        "The first row must name each column."
    );
    ensure!(
        header.iter().collect::<HashSet<_>>().len() == header.len(),
        "Column names must be unique."
    );
    Ok(header)
}

fn normalize_row(
    mut row: Vec<Value>,
    count: usize,
    source_row: usize,
    workbook: bool,
) -> Result<Vec<Value>> {
    if workbook {
        ensure!(
            row.iter().skip(count).all(is_blank),
            "Row {source_row} contains values outside the named columns."
        );
        row.resize(count, Value::Null);
    }
    ensure!(
        row.len() == count,
        "Row {source_row} has {} fields. Expected {count}.",
        row.len()
    );
    Ok(row)
}

fn json_serialized(value: &Value, options: &Options, indent: Option<usize>) -> Result<String> {
    let json = if options.compact || indent.is_none() {
        serde_json::to_string(value)?
    } else {
        let padding = vec![b' '; indent.unwrap()];
        let mut bytes = Vec::new();
        value.serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes,
            serde_json::ser::PrettyFormatter::with_indent(&padding),
        ))?;
        String::from_utf8(bytes)?
    };
    if !options.ascii_json {
        return Ok(json);
    }
    let mut escaped = String::with_capacity(json.len());
    for character in json.chars() {
        if character.is_ascii() {
            escaped.push(character);
        } else {
            use std::fmt::Write;
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(escaped, "\\u{unit:04x}")?;
            }
        }
    }
    Ok(escaped)
}

use serde::Serialize;

fn yaml_inline(value: &Value) -> bool {
    match value {
        Value::Array(array) => array.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => true,
    }
}

fn yaml_block(
    output: &mut impl Write,
    value: &Value,
    indent: usize,
    depth: usize,
    eol: &str,
) -> Result<()> {
    let pad = " ".repeat(indent * depth);
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, value) in map {
                write!(output, "{pad}{}:", serde_json::to_string(key)?)?;
                if yaml_inline(value) {
                    write!(output, " {}{eol}", serde_json::to_string(value)?)?;
                } else {
                    write!(output, "{eol}")?;
                    yaml_block(output, value, indent, depth + 1, eol)?;
                }
            }
        }
        Value::Array(array) if !array.is_empty() => {
            for value in array {
                write!(output, "{pad}-")?;
                if yaml_inline(value) {
                    write!(output, " {}{eol}", serde_json::to_string(value)?)?;
                } else {
                    write!(output, "{eol}")?;
                    yaml_block(output, value, indent, depth + 1, eol)?;
                }
            }
        }
        _ => write!(output, "{pad}{}{eol}", serde_json::to_string(value)?)?,
    }
    Ok(())
}

fn write_one_value(
    output: &mut impl Write,
    value: &Value,
    target: &str,
    options: &Options,
) -> Result<()> {
    let eol = options.eol("\n");
    if target == "yaml" && !options.yaml_flow {
        return yaml_block(
            output,
            value,
            options.yaml_indent.unwrap_or(2) as usize,
            0,
            eol,
        );
    }
    let indent = if target == "yaml" {
        None
    } else {
        Some(options.json_indent.unwrap_or(2) as usize)
    };
    let value = json_serialized(value, options, indent)?;
    write!(output, "{}{eol}", value.replace('\n', eol))?;
    Ok(())
}

fn write_values<I: IntoIterator<Item = Result<Value>>>(
    destination: &Path,
    target: &str,
    values: I,
    options: &Options,
) -> Result<()> {
    let mut output = BufWriter::new(File::create(destination)?);
    let eol = options.eol("\n");
    match target {
        "jsonl" => {
            for value in values {
                write!(
                    &mut output,
                    "{}{eol}",
                    json_serialized(&value?, options, None)?
                )?;
            }
        }
        "yaml" if !options.yaml_flow => {
            let mut saw_value = false;
            for value in values {
                saw_value = true;
                let value = value?;
                if yaml_inline(&value) {
                    write!(&mut output, "- {}{eol}", serde_json::to_string(&value)?)?;
                } else {
                    write!(&mut output, "-{eol}")?;
                    yaml_block(
                        &mut output,
                        &value,
                        options.yaml_indent.unwrap_or(2) as usize,
                        1,
                        eol,
                    )?;
                }
            }
            if !saw_value {
                write!(&mut output, "[]{eol}")?;
            }
        }
        _ => {
            write!(&mut output, "[")?;
            let pretty = target != "yaml" && !options.compact;
            let indent = options.json_indent.unwrap_or(2) as usize;
            let pad = " ".repeat(indent);
            let mut saw_value = false;
            for value in values {
                if saw_value {
                    write!(&mut output, ",")?;
                }
                saw_value = true;
                if pretty {
                    write!(&mut output, "{eol}{pad}")?;
                }
                let value = json_serialized(&value?, options, pretty.then_some(indent))?;
                write!(
                    &mut output,
                    "{}",
                    value.replace('\n', &format!("{eol}{pad}"))
                )?;
            }
            if saw_value && pretty {
                write!(&mut output, "{eol}")?;
            }
            write!(&mut output, "]{eol}")?;
        }
    }
    output.flush()?;
    Ok(())
}

fn write_csv<I: IntoIterator<Item = Result<Vec<Value>>>>(
    destination: &Path,
    target: &str,
    rows: I,
    options: &Options,
) -> Result<()> {
    let separator = delimiter(target, options.delimiter.as_deref());
    let eol = if options.eol("\r\n") == "\r\n" {
        csv::Terminator::CRLF
    } else {
        csv::Terminator::Any(b'\n')
    };
    let encoding = text::encoding(options.output_encoding.as_deref().unwrap_or("utf-8"))?;
    let mut output = BufWriter::new(File::create(destination)?);
    output.write_all(encoding.bom(options.bom))?;
    let mut buffer = Vec::new();
    if encoding.is_utf8() {
        let mut writer = csv::WriterBuilder::new()
            .delimiter(separator)
            .terminator(eol)
            .from_writer(output);
        for row in rows {
            writer.write_record(row?.iter().map(cell_string))?;
        }
        writer.flush()?;
    } else {
        for row in rows {
            let mut writer = csv::WriterBuilder::new()
                .delimiter(separator)
                .terminator(eol)
                .from_writer(buffer);
            writer.write_record(row?.iter().map(cell_string))?;
            buffer = writer.into_inner()?;
            output.write_all(&encoding.encode(std::str::from_utf8(&buffer)?)?)?;
            buffer.clear();
        }
        output.flush()?;
    }
    Ok(())
}

fn write_xlsx<I: IntoIterator<Item = Result<Vec<Value>>>>(
    destination: &Path,
    rows: I,
    sheet: &str,
) -> Result<()> {
    let mut book = rust_xlsxwriter::Workbook::new();
    let writer = book.add_worksheet_with_constant_memory()?.set_name(sheet)?;
    for (index, row) in rows.into_iter().enumerate() {
        for (column, value) in row?.iter().enumerate() {
            let (row, column) = (u32::try_from(index)?, u16::try_from(column)?);
            match value {
                Value::Null => {}
                Value::Bool(value) => {
                    writer.write_boolean(row, column, *value)?;
                }
                Value::Number(value) => {
                    let text = value.to_string();
                    if (value.is_i64() || value.is_u64()) && text.trim_start_matches('-').len() > 15
                    {
                        writer.write_string(row, column, text)?;
                    } else {
                        writer.write_number(
                            row,
                            column,
                            value.as_f64().context("Unsupported Excel number")?,
                        )?;
                    }
                }
                _ => {
                    writer.write_string(row, column, cell_string(value))?;
                }
            }
        }
    }
    book.save(destination)?;
    Ok(())
}

const ODS_MIME: &str = "application/vnd.oasis.opendocument.spreadsheet";

fn write_ods<I: IntoIterator<Item = Result<Vec<Value>>>>(
    destination: &Path,
    rows: I,
    sheet: &str,
) -> Result<()> {
    let mut archive = zip::ZipWriter::new(File::create(destination)?);
    let plain =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    archive.start_file("mimetype", plain)?;
    archive.write_all(ODS_MIME.as_bytes())?;
    archive.start_file("META-INF/manifest.xml", plain)?;
    write!(
        archive,
        r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2"><manifest:file-entry manifest:full-path="/" manifest:media-type="{ODS_MIME}" manifest:version="1.2"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#
    )?;
    archive.start_file("content.xml", plain)?;
    write!(
        archive,
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet><table:table table:name="{}">"#,
        text::escape_markup(sheet)
    )?;
    for row in rows {
        archive.write_all(b"<table:table-row>")?;
        for cell in row? {
            match cell {
                Value::Null => archive.write_all(b"<table:table-cell/>")?,
                Value::Bool(value) => write!(
                    archive,
                    r#"<table:table-cell office:value-type="boolean" office:boolean-value="{value}"/>"#
                )?,
                Value::Number(value) => write!(
                    archive,
                    r#"<table:table-cell office:value-type="float" office:value="{value}"/>"#
                )?,
                _ => write!(
                    archive,
                    r#"<table:table-cell office:value-type="string"><text:p>{}</text:p></table:table-cell>"#,
                    text::escape_markup(&cell_string(&cell))
                )?,
            }
        }
        archive.write_all(b"</table:table-row>")?;
    }
    archive.write_all(
        b"</table:table></office:spreadsheet></office:body></office:document-content>",
    )?;
    archive.finish()?;
    Ok(())
}

fn table<I: Iterator<Item = Result<Vec<Value>>>>(
    destination: &Path,
    target: &str,
    header: Vec<String>,
    rows: I,
    options: &Options,
) -> Result<()> {
    if registry::is_structured(target) {
        let values = rows.map(|row| Ok(Value::Object(header.iter().cloned().zip(row?).collect())));
        return write_values(destination, target, values, options);
    }
    let rows = std::iter::once(Ok(header.into_iter().map(Value::String).collect())).chain(rows);
    match target {
        "csv" | "tsv" => write_csv(destination, target, rows, options),
        "xlsx" => write_xlsx(
            destination,
            rows,
            options.sheet_name.as_deref().unwrap_or("Data"),
        ),
        "ods" => write_ods(
            destination,
            rows,
            options.sheet_name.as_deref().unwrap_or("Data"),
        ),
        _ => bail!("Unknown table target."),
    }
}

fn from_table<I: Iterator<Item = Result<Vec<Value>>>>(
    mut rows: I,
    destination: &Path,
    target: &str,
    options: &Options,
    workbook: bool,
) -> Result<()> {
    let mut first = rows.next().transpose()?.unwrap_or_default();
    if workbook {
        while first.last().is_some_and(is_blank) {
            first.pop();
        }
    }
    let header = header_names(&first)?;
    let width = header.len();
    table(
        destination,
        target,
        header,
        rows.enumerate()
            .map(|(index, row)| normalize_row(row?, width, index + 2, workbook)),
        options,
    )
}

fn from_records<I: Iterator<Item = Result<Value>>>(
    mut records: I,
    destination: &Path,
    target: &str,
    options: &Options,
) -> Result<()> {
    let first = records
        .next()
        .transpose()?
        .context("Table exports require a nonempty array or stream of objects.")?;
    let Value::Object(obj) = &first else {
        bail!("Table exports require objects.");
    };
    let header = header_names(&obj.keys().cloned().map(Value::String).collect::<Vec<_>>())?;
    let columns = header.clone();
    let rows = std::iter::once(Ok(first))
        .chain(records)
        .enumerate()
        .map(|(index, value)| {
            let Value::Object(mut map) = value? else {
                bail!(
                    "Record {} must have the same fields as record 1.",
                    index + 1
                );
            };
            ensure!(
                map.len() == columns.len(),
                "Record {} has different fields.",
                index + 1
            );
            columns
                .iter()
                .map(|column| {
                    let value = map
                        .shift_remove(column)
                        .with_context(|| format!("Record {} has different fields.", index + 1))?;
                    ensure!(
                        !value.is_array() && !value.is_object(),
                        "Record {} has a nested value.",
                        index + 1
                    );
                    Ok(value)
                })
                .collect()
        });
    table(destination, target, header, rows, options)
}

fn csv_input<R: Read>(
    reader: R,
    destination: &Path,
    job: &Job,
    encoding: text::TextEncoding,
) -> Result<()> {
    let mut csv = csv::ReaderBuilder::new()
        .delimiter(delimiter(
            &job.source_format,
            job.options.input_delimiter.as_deref(),
        ))
        .has_headers(false)
        .from_reader(reader);
    let rows = csv.byte_records().map(|row| {
        row?.iter()
            .map(|field| Ok(encoding.decode(field, false)?.into_owned().into()))
            .collect()
    });
    from_table(rows, destination, &job.target, &job.options, false)
}

fn json_lines<R: BufRead>(
    mut reader: R,
    destination: &Path,
    job: &Job,
    encoding: text::TextEncoding,
) -> Result<()> {
    let mut buffer = Vec::new();
    let mut index = 0;
    let values = std::iter::from_fn(move || {
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) => return None,
                Err(error) => return Some(Err(error.into())),
                Ok(_) => {
                    index += 1;
                    match encoding.decode(&buffer, index == 1) {
                        Ok(line) if line.trim().is_empty() => continue,
                        Ok(line) => {
                            return Some(
                                parse_json(&line)
                                    .with_context(|| format!("JSON Lines line {index}")),
                            );
                        }
                        Err(error) => return Some(Err(error)),
                    }
                }
            }
        }
    });
    if registry::is_structured(&job.target) {
        write_values(destination, &job.target, values, &job.options)
    } else {
        from_records(values, destination, &job.target, &job.options)
    }
}

pub(crate) fn convert(source: &Path, destination: &Path, job: &Job) -> Result<()> {
    let fmt = job.source_format.as_str();
    let target = job.target.as_str();
    let options = &job.options;
    let encoding = text::encoding(&options.encoding)?;
    match fmt {
        "csv" | "tsv" if encoding.is_utf16() => {
            let bytes = fs::read(source)?;
            let decoded = encoding.decode(&bytes, true)?;
            csv_input(
                Cursor::new(decoded.as_bytes()),
                destination,
                job,
                text::encoding("utf-8")?,
            )
        }
        "csv" | "tsv" => csv_input(File::open(source)?, destination, job, encoding),
        "xlsx" | "xls" | "xlsb" | "ods" => {
            let mut book = match fmt {
                "xlsx" => Sheets::Xlsx(open_workbook(source)?),
                "xls" => Sheets::Xls(open_workbook(source)?),
                "xlsb" => Sheets::Xlsb(open_workbook(source)?),
                _ => Sheets::Ods(open_workbook(source)?),
            };
            let names = book.sheet_names();
            let selected = match options.sheet.as_deref() {
                None if names.len() == 1 => &names[0],
                None => bail!(
                    "Choose a worksheet with --sheet. Available sheets: {}",
                    names.join(", ")
                ),
                Some(sheet) => names
                    .iter()
                    .find(|name| name.as_str() == sheet)
                    .or_else(|| {
                        sheet
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| index.checked_sub(1))
                            .and_then(|index| names.get(index))
                    })
                    .with_context(|| {
                        format!(
                            "Worksheet {sheet} was not found. Available sheets: {}",
                            names.join(", ")
                        )
                    })?,
            };
            let rows = book.worksheet_range(selected)?;
            from_table(
                rows.rows().map(|row| row.iter().map(sheet_value).collect()),
                destination,
                target,
                options,
                true,
            )
        }
        "jsonl" if encoding.is_utf16() => {
            let bytes = fs::read(source)?;
            let decoded = encoding.decode(&bytes, true)?;
            json_lines(
                Cursor::new(decoded.as_bytes()),
                destination,
                job,
                text::encoding("utf-8")?,
            )
        }
        "jsonl" => json_lines(
            BufReader::new(File::open(source)?),
            destination,
            job,
            encoding,
        ),
        "json" | "yaml" => {
            let bytes = fs::read(source)?;
            let source = encoding.decode(&bytes, true)?;
            let value = if fmt == "json" {
                parse_json(&source)?
            } else {
                yaml_value(serde_yaml_ng::from_str(&source)?)?
            };
            match target {
                "json" | "yaml" => {
                    let mut writer = BufWriter::new(File::create(destination)?);
                    write_one_value(&mut writer, &value, target, options)?;
                    writer.flush()?;
                    Ok(())
                }
                "jsonl" => write_values(
                    destination,
                    target,
                    match value {
                        Value::Array(array) => array,
                        other => vec![other],
                    }
                    .into_iter()
                    .map(Ok),
                    options,
                ),
                _ => {
                    let Value::Array(array) = value else {
                        bail!("Table exports require an array of objects.");
                    };
                    from_records(array.into_iter().map(Ok), destination, target, options)
                }
            }
        }
        _ => bail!("Unsupported data source."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_checks_nested_duplicate_keys() {
        assert!(parse_json(r#"{"group":{"name":"first","name":"second"}}"#).is_err());
        assert_eq!(
            parse_json(r#"{"name":["example",2,true,null]}"#).unwrap(),
            serde_json::json!({"name":["example",2,true,null]})
        );
    }
}

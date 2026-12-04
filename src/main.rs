use anyhow::{Context, Result, bail, ensure};
use file_convert::{OPTIONS, Options, Request, batch, normalize};
use serde_json::{Map, Value, json};
use std::{
    ffi::{OsStr, OsString},
    io,
    path::PathBuf,
    process::ExitCode,
};

const USAGE: &str = "\
File Convert

  file-convert doctor          Show installed engines
  file-convert formats [--from EXT] [--search TEXT]
  file-convert plan|convert FILE ... --to EXT [--output-dir DIR] [--recursive]
  file-convert plan|convert --manifest BATCH.json [--output-dir DIR]
  file-convert plan|convert --stdin --from EXT --to EXT [--name NAME]
  file-convert pdf-evidence SOURCE.pdf --pdf-pages 2,4-6 -o NEW_DIR [--dpi 150]

Use -o FILE for one exact output, --jobs 1..8 for batch workers, and
--print-json for the schema-version-1 JSON response. Run formats --from EXT
--print-json for each conversion's available settings.";

#[derive(Default)]
struct Arguments {
    paths: Vec<PathBuf>,
    source: Option<String>,
    target: Option<String>,
    search: String,
    output: Option<PathBuf>,
    directory: Option<PathBuf>,
    manifest: Option<PathBuf>,
    inline_name: Option<String>,
    inline: bool,
    recursive: bool,
    jobs: Option<usize>,
    options: Map<String, Value>,
}

fn option_value(
    arguments: &[OsString],
    index: &mut usize,
    inline: Option<&OsStr>,
) -> Result<OsString> {
    if let Some(inline) = inline {
        return Ok(inline.to_owned());
    }
    *index += 1;
    arguments
        .get(*index)
        .cloned()
        .context("Missing option value")
}

fn split_long_option(argument: &OsStr) -> (&OsStr, Option<&OsStr>) {
    let bytes = argument.as_encoded_bytes();
    if bytes.starts_with(b"--")
        && let Some(separator) = bytes.iter().position(|byte| *byte == b'=')
        && let Ok(name) = std::str::from_utf8(&bytes[..separator])
    {
        // The tail comes from this OsStr and starts immediately after ASCII '='.
        let value = unsafe { OsStr::from_encoded_bytes_unchecked(&bytes[separator + 1..]) };
        return (OsStr::new(name), Some(value));
    }
    (argument, None)
}

fn as_text(value: OsString) -> Result<String> {
    value
        .into_string()
        .map_err(|_| anyhow::anyhow!("Option value is not Unicode"))
}

fn parse(arguments: &[OsString], operation: &str) -> Result<Arguments> {
    let mut result = Arguments::default();
    let mut index = 0;
    while let Some(argument) = arguments.get(index) {
        let (flag, inline) = split_long_option(argument);
        ensure!(operation != "doctor", "doctor accepts only --print-json.");
        if operation == "pdf-evidence" {
            ensure!(
                matches!(
                    flag.to_str(),
                    Some("--" | "--pdf-pages" | "--dpi" | "-o" | "--output")
                ) || !flag.as_encoded_bytes().starts_with(b"-"),
                "Use pdf-evidence SOURCE.pdf --pdf-pages 2,4-6 -o NEW_DIR [--dpi 150]."
            );
        }
        if operation == "formats" {
            ensure!(
                matches!(flag.to_str(), Some("--from" | "--search")),
                "formats accepts only --from EXT, --search TEXT and --print-json."
            );
        }
        if inline.is_some() {
            ensure!(
                !matches!(flag.to_str(), Some("--" | "--stdin" | "--recursive")),
                "{} does not take a value.",
                flag.to_string_lossy()
            );
        }
        match flag.to_str() {
            Some("--") => {
                result
                    .paths
                    .extend(arguments[index + 1..].iter().map(PathBuf::from));
                break;
            }
            Some("--from") => {
                result.source = Some(as_text(option_value(arguments, &mut index, inline)?)?)
            }
            Some("--to") => {
                result.target = Some(as_text(option_value(arguments, &mut index, inline)?)?)
            }
            Some("--search") => {
                result.search = as_text(option_value(arguments, &mut index, inline)?)?
            }
            Some("--output-dir") => {
                result.directory = Some(option_value(arguments, &mut index, inline)?.into())
            }
            Some("-o" | "--output") => {
                result.output = Some(option_value(arguments, &mut index, inline)?.into())
            }
            Some("--manifest") => {
                result.manifest = Some(option_value(arguments, &mut index, inline)?.into())
            }
            Some("--name") => {
                result.inline_name = Some(as_text(option_value(arguments, &mut index, inline)?)?)
            }
            Some("--stdin") => result.inline = true,
            Some("--recursive") => result.recursive = true,
            Some("--jobs") => {
                result.jobs = Some(
                    as_text(option_value(arguments, &mut index, inline)?)?
                        .parse()
                        .context("Invalid job count")?,
                )
            }
            Some(flag) if flag.starts_with("--") => {
                let key = flag.trim_start_matches("--").replace('-', "_");
                let setting = OPTIONS
                    .iter()
                    .find(|setting| setting.name == key)
                    .with_context(|| format!("Unknown option {flag}."))?;
                let value = if setting.kind == "toggle" {
                    ensure!(inline.is_none(), "{flag} does not take a value.");
                    Value::Bool(true)
                } else {
                    let text = as_text(
                        option_value(arguments, &mut index, inline)
                            .with_context(|| format!("{flag} requires a value"))?,
                    )?;
                    match setting.kind {
                        "integer" => text
                            .parse::<i64>()
                            .with_context(|| format!("{flag} needs a whole number"))?
                            .into(),
                        "number" => Value::Number(
                            serde_json::Number::from_f64(text.parse()?)
                                .context("Expected a finite number")?,
                        ),
                        _ => text.into(),
                    }
                };
                result.options.insert(key, value);
            }
            Some(flag) if flag.starts_with('-') => {
                bail!("Unknown option {flag}. Put -- before paths that begin with a dash.")
            }
            _ => result.paths.push(flag.into()),
        }
        index += 1;
    }
    if operation != "formats" {
        ensure!(result.search.is_empty(), "--search belongs to formats.");
    }
    Ok(result)
}

fn requests(arguments: &mut Arguments, perform: bool) -> Result<Vec<Request>> {
    batch::require_paths(
        &arguments.paths,
        arguments.inline,
        arguments.manifest.as_deref(),
    )?;
    ensure!(
        arguments.output.is_none() || arguments.directory.is_none(),
        "Choose --output or --output-dir."
    );
    if let Some(jobs) = arguments.jobs {
        ensure!((1..=8).contains(&jobs), "Jobs must be between 1 and 8.");
    }
    let options: Options =
        serde_json::from_value(Value::Object(std::mem::take(&mut arguments.options)))?;
    if let Some(path) = &arguments.manifest {
        ensure!(
            !arguments.recursive
                && arguments.target.is_none()
                && arguments.source.is_none()
                && arguments.output.is_none()
                && arguments.inline_name.is_none(),
            "With --manifest, specify individual inputs and targets inside the manifest."
        );
        return batch::read_manifest(path, &options);
    }
    let target = arguments
        .target
        .clone()
        .context("Specify a target format with --to.")?;
    if arguments.inline {
        let source = arguments
            .source
            .as_deref()
            .map(normalize)
            .context("--stdin requires --from.")?;
        ensure!(
            !arguments.recursive,
            "--recursive requires a directory input."
        );
        let mut stdin = io::stdin().lock();
        let reader = perform.then_some(&mut stdin as &mut dyn io::Read);
        return Ok(vec![batch::stdin_request(
            target,
            source,
            arguments.inline_name.as_deref().unwrap_or("stdin"),
            options,
            arguments.output.clone(),
            reader,
        )?]);
    }
    ensure!(
        arguments.inline_name.is_none(),
        "--name only applies to --stdin."
    );
    let inputs = batch::scan(&arguments.paths, arguments.recursive, &target)?;
    ensure!(
        arguments.output.is_none() || inputs.len() == 1,
        "Use --output-dir for multiple inputs."
    );
    Ok(inputs
        .into_iter()
        .map(|path| Request {
            source: file_convert::Input::Path(path),
            target: target.clone(),
            options: options.clone(),
            source_format: arguments.source.clone(),
            output: arguments.output.clone(),
        })
        .collect())
}

fn run(command: &str, arguments: &[OsString]) -> Result<(u8, Value)> {
    let mut args = parse(arguments, command)?;
    let data = match command {
        "formats" => {
            json!({ "formats": batch::describe_formats(args.source.as_deref(), &args.search) })
        }
        "doctor" => json!({ "engines": batch::describe_tools() }),
        "pdf-evidence" => {
            ensure!(args.paths.len() == 1, "Provide one source PDF.");
            let output = args
                .output
                .as_deref()
                .context("Provide a new output directory with -o.")?;
            let selection = args
                .options
                .get("pdf_pages")
                .and_then(Value::as_str)
                .context("Select PDF pages with --pdf-pages, for example 2,4-6.")?;
            let dpi = u32::try_from(
                args.options
                    .get("dpi")
                    .and_then(Value::as_i64)
                    .unwrap_or(150),
            )
            .context("Enter a resolution from 36 to 600 DPI.")?;
            let evidence =
                file_convert::pdf_evidence::create(&args.paths[0], selection, output, dpi)?;
            json!({"output": output, "receipt": output.join("evidence.json"), "evidence": evidence})
        }
        "plan" | "convert" => {
            let perform = command == "convert";
            let requests = requests(&mut args, perform)?;
            if perform {
                file_convert::cancel::install()?;
            }
            let items = batch::plan(requests, args.directory.as_deref())?;
            let results = if perform {
                batch::execute(&items, args.jobs.unwrap_or(2))?
            } else {
                items.iter().map(|item| item.report().clone()).collect()
            };
            let expected = if perform { "converted" } else { "ready" };
            let code = if file_convert::cancel::requested() {
                130
            } else {
                u8::from(results.iter().any(|result| result["status"] != expected))
            };
            return Ok((code, json!({ "results": results })));
        }
        _ => bail!("Unknown command {command}. Run file-convert --help."),
    };
    Ok((0, data))
}

fn print_human(report: &Value) {
    if let Some(error) = report["error"].as_str() {
        eprintln!("{error}");
    }
    if let Some(receipt) = report["receipt"].as_str() {
        println!("Saved PDF evidence receipt at {receipt}");
    }
    if let Some(items) = report["results"].as_array() {
        for item in items {
            let status = item["status"].as_str().unwrap_or("");
            let source = item["input"].as_str().unwrap_or("");
            if let Some(output) = item["output"].as_str() {
                println!("{status:>9}  {source} → {output}");
            } else {
                println!("{status:>9}  {source}");
            }
            if let Some(error) = item["error"].as_str() {
                eprintln!("             {error}");
            }
        }
    }
    if let Some(formats) = report["formats"].as_array() {
        for format in formats {
            let extension = format["extension"].as_str().unwrap_or("");
            let name = format["name"].as_str().unwrap_or("");
            let available = if format["available"] == true {
                ""
            } else {
                " (engine unavailable)"
            };
            println!(".{extension:<6} {name}{available}");
        }
    }
    if let Some(engines) = report["engines"].as_object() {
        for (name, value) in engines {
            println!(
                "{name}: {}",
                value
                    .as_str()
                    .unwrap_or(if value.is_null() || value == false {
                        "missing"
                    } else {
                        "available"
                    })
            );
        }
    }
}

fn main() -> ExitCode {
    let mut args = Vec::new();
    let mut print_json = false;
    let mut positional = false;
    for value in std::env::args_os().skip(1) {
        if !positional && value == "--print-json" {
            print_json = true;
        } else {
            if value == "--" {
                positional = true;
            }
            args.push(value);
        }
    }
    if args.first().is_some_and(|flag| flag == "--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args
        .first()
        .is_some_and(|flag| flag == "--help" || flag == "-h" || flag == "help")
        || args
            .get(1)
            .is_some_and(|flag| flag == "--help" || flag == "-h")
    {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.is_empty() && !print_json {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let command = args.first().and_then(|value| value.to_str()).unwrap_or("");
    let (code, mut report) = match run(command, args.get(1..).unwrap_or_default()) {
        Ok(result) => result,
        Err(error) => (2, json!({"error": format!("{error:#}")})),
    };
    report["schema_version"] = 1.into();
    report["command"] = command.into();
    report["ok"] = (code == 0).into();
    report["exit_code"] = code.into();
    if print_json {
        println!("{report}");
    } else {
        print_human(&report);
    }
    ExitCode::from(code)
}

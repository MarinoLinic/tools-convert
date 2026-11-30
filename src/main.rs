use anyhow::{Context, Result, bail};
#[cfg(feature = "desktop")]
use file_convert::desktop;
use file_convert::{execute, formats, plan};
use serde_json::json;
use std::path::PathBuf;

fn main() -> std::process::ExitCode {
    match run() {
        Ok(code) => std::process::ExitCode::from(code),
        Err(error) => {
            eprintln!("{error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<u8> {
    let mut args = std::env::args_os().skip(1);
    let Some(command) = args.next() else {
        #[cfg(not(feature = "desktop"))]
        bail!("Use --help for headless commands or rebuild with the default desktop feature");
        #[cfg(feature = "desktop")]
        {
            desktop::open()?;
            return Ok(0);
        }
    };
    let rest: Vec<_> = args.collect();
    let value = |name: &str| rest.windows(2).find(|p| p[0] == name).map(|p| &p[1]);
    let answer = match command.to_str() {
        #[cfg(feature = "desktop")]
        Some("--render-review") => {
            desktop::capture(
                PathBuf::from(rest.first().context("Choose a new PNG destination")?),
                rest.get(1)
                    .and_then(|name| name.to_str())
                    .unwrap_or("queue"),
            )?;
            return Ok(0);
        }
        Some("--help" | "help") => {
            println!(
                "File Convert\n  file-convert                      Open the desktop\n  file-convert formats --from EXT   Show supported routes as JSON\n  file-convert plan FILE --to EXT --output-dir DIR\n  file-convert convert FILE --to EXT --output-dir DIR"
            );
            return Ok(0);
        }
        Some("formats") => {
            json!({"schema_version":1,"targets":formats(value("--from").and_then(|s|s.to_str()).context("Provide --from EXT")?)})
        }
        Some("plan" | "convert") => {
            let input = PathBuf::from(rest.first().context("Give one input file")?);
            let target = value("--to")
                .and_then(|s| s.to_str())
                .context("Provide --to EXT")?;
            let out = PathBuf::from(value("--output-dir").context("Provide --output-dir DIR")?);
            let job = plan(&input, target, &out)?;
            if command == "plan" {
                json!({"schema_version":1,"job":job})
            } else {
                let file = execute(&job)?;
                json!({"schema_version":1,"results":[{"status":"converted","bytes":file.metadata()?.len(),"output":file}]})
            }
        }
        _ => bail!("Use file-convert --help for supported commands"),
    };
    println!("{}", serde_json::to_string(&answer)?);
    Ok(0)
}

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use filljournal_demo::{generate_dataset, serialize_dataset, OutputFormat, DEFAULT_SEED};

#[derive(Debug, PartialEq, Eq)]
struct CliConfig {
    seed: u64,
    format: OutputFormat,
    output: Option<PathBuf>,
    show_help: bool,
}

fn usage_text() -> String {
    format!(
        "Usage: filljournal-demo [OPTIONS]\n\n\
         Generate deterministic synthetic demo data for FillJournal.\n\n\
         Options:\n\
           --seed <u64>          Seed for deterministic generation (default: {DEFAULT_SEED})\n\
           --format <json|csv>   Output serialization format (default: json)\n\
           -o, --output <path>   Write output bytes to a file instead of stdout\n\
           -h, --help            Show this help message\n"
    )
}

fn parse_args<I>(args: I) -> Result<CliConfig, String>
where
    I: IntoIterator<Item = String>,
{
    let mut seed = DEFAULT_SEED;
    let mut format = OutputFormat::Json;
    let mut output = None;
    let mut show_help = false;

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if arg == "-h" || arg == "--help" {
            show_help = true;
        } else if arg == "--seed" {
            let value = iter
                .next()
                .ok_or_else(|| "missing value for --seed".to_string())?;
            seed = parse_seed(&value)?;
        } else if let Some(value) = arg.strip_prefix("--seed=") {
            seed = parse_seed(value)?;
        } else if arg == "--format" {
            let value = iter
                .next()
                .ok_or_else(|| "missing value for --format".to_string())?;
            format = value.parse().map_err(|err| format!("{err}"))?;
        } else if let Some(value) = arg.strip_prefix("--format=") {
            format = value.parse().map_err(|err| format!("{err}"))?;
        } else if arg == "-o" || arg == "--output" {
            let value = iter
                .next()
                .ok_or_else(|| "missing value for --output".to_string())?;
            if value.is_empty() {
                return Err("output path must not be empty".to_string());
            }
            output = Some(PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--output=") {
            if value.is_empty() {
                return Err("output path must not be empty".to_string());
            }
            output = Some(PathBuf::from(value));
        } else {
            return Err(format!("unrecognized argument '{arg}'"));
        }
    }

    Ok(CliConfig {
        seed,
        format,
        output,
        show_help,
    })
}

fn parse_seed(value: &str) -> Result<u64, String> {
    value.parse::<u64>().map_err(|_| {
        format!("invalid --seed value '{value}' (expected an unsigned 64-bit integer)")
    })
}

fn run<I>(args: I) -> Result<(), String>
where
    I: IntoIterator<Item = String>,
{
    let config = parse_args(args)?;

    if config.show_help {
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(usage_text().as_bytes())
            .map_err(|err| format!("failed to write help text: {err}"))?;
        return Ok(());
    }

    let dataset = generate_dataset(config.seed);
    let bytes = serialize_dataset(&dataset, config.format).map_err(|err| err.to_string())?;

    if let Some(path) = config.output {
        fs::write(&path, &bytes)
            .map_err(|err| format!("failed to write '{}': {err}", path.display()))?;
    } else {
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(&bytes)
            .map_err(|err| format!("failed to write to stdout: {err}"))?;
    }

    Ok(())
}

fn main() -> ExitCode {
    match run(env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            let _ = writeln!(io::stderr(), "error: {message}\n\n{}", usage_text());
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn parses_defaults() {
        let config = parse_args(to_args(&[])).expect("default args should parse");
        assert_eq!(
            config,
            CliConfig {
                seed: DEFAULT_SEED,
                format: OutputFormat::Json,
                output: None,
                show_help: false,
            }
        );
    }

    #[test]
    fn parses_custom_seed_format_and_output() {
        let config = parse_args(to_args(&["--seed", "42", "--format=csv", "-o", "demo.csv"]))
            .expect("custom args should parse");

        assert_eq!(
            config,
            CliConfig {
                seed: 42,
                format: OutputFormat::Csv,
                output: Some(PathBuf::from("demo.csv")),
                show_help: false,
            }
        );
    }

    #[test]
    fn rejects_invalid_seed_and_unknown_flags() {
        assert!(parse_args(to_args(&["--seed", "not-a-number"])).is_err());
        assert!(parse_args(to_args(&["--format", "xml"])).is_err());
        assert!(parse_args(to_args(&["--unknown"])).is_err());
    }
}

use std::env;
use std::io::{self, Write};

use anyhow::{Context, Result, bail};
use momokaya_cargo_identity::{component_directory, query};

fn run() -> Result<()> {
    let mut arguments = env::args_os().skip(1);
    if arguments.next().as_deref() != Some(std::ffi::OsStr::new("momokaya-rustc-identity")) {
        bail!("use cargo momokaya-rustc-identity [--config KEY=VALUE|PATH]");
    }
    let mut config = Vec::new();
    while let Some(argument) = arguments.next() {
        let argument = argument.to_str().context("argument is not UTF-8")?;
        if argument == "--config" {
            config.push(
                arguments
                    .next()
                    .context("--config requires a value")?
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("--config value is not UTF-8"))?,
            );
        } else if let Some(value) = argument.strip_prefix("--config=") {
            config.push(value.to_owned());
        } else {
            bail!("unsupported argument; use --config KEY=VALUE|PATH");
        }
    }
    let directory = component_directory(&env::current_dir()?)?;
    let version = query(&directory, &config)?;
    io::stdout().lock().write_all(version.as_bytes())?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

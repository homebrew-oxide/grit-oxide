// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! Converts images for the Nintendo DS and Game Boy Advance.

#![forbid(unsafe_code)]

mod args;
mod host;
mod options;
mod run;

use std::{env, fs, process::ExitCode};

use libgrit::{Failed, GRIT_VERSION, Host, Level, Result};

use args::Args;
use host::Computer;

const HELP: &str = include_str!("help.txt");

fn main() -> ExitCode {
    let line: Vec<String> = env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if matches!(
        line.first().map(String::as_str),
        None | Some("-?" | "--help")
    ) {
        print!("---grit v{GRIT_VERSION} ---\n{HELP}");
        return ExitCode::SUCCESS;
    }
    match run(&Args::new(line, |path| fs::read(path).ok())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failed) => ExitCode::FAILURE,
    }
}

#[doc(alias = "run_main")]
fn run(args: &Args) -> Result {
    let host = &mut Computer::new(log_level(args));
    let images = args.images();
    if images.is_empty() {
        host.log(Level::Error, format_args!("No source files.\n"));
        return Err(Failed);
    }
    host.log(Level::Status, format_args!("---grit v{GRIT_VERSION} ---\n"));
    run::check(args, &images, host).inspect_err(|_| {
        host.log(Level::Error, format_args!("Bad arguments\n"));
    })?;
    let result = run::convert(args, &images, host);
    host.log(Level::Status, format_args!("Done!\n"));
    result
}

#[doc(alias = "grit_parse_log")]
fn log_level(args: &Args) -> Level {
    match args.text("-W", "").bytes().next() {
        Some(b'2' | b'w') => Level::Warning,
        Some(b'3' | b's') => Level::Status,
        _ => Level::Error,
    }
}

// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! Conversion of all images of a call.

use cldib::Bitmap;
use grit_image::Format;
use libgrit::{Failed, Host, Job, Level, Options, Result, Shared, path, run, run_shared};

use crate::{args::Args, options::Settings};

macro_rules! log {
    ($host:expr, $level:ident, $($message:tt)*) => {
        $host.log(Level::$level, format_args!($($message)*))
    };
}

/// Looks for options that do not fit together.
#[doc(alias = "args_validate")]
pub fn check(args: &Args, images: &[String], host: &mut dyn Host) -> Result {
    let mut result = Ok(());
    let mut illegal = |condition, reason| {
        if condition {
            log!(host, Error, "Illegal option: {reason}.\n");
            result = Err(Failed);
        }
    };
    let many = images.len() > 1;
    illegal(
        many && args.has("-o") && !args.has("-fa"),
        "multifile run with -o but no -fa",
    );
    illegal(many && args.has("-s"), "multifile run with -s");
    illegal(args.has("-gt") && args.has("-gb"), "-gt and -gb");
    result
}

/// Converts every image, with its own output or with shared data.
pub fn convert(args: &Args, images: &[String], host: &mut dyn Host) -> Result {
    if args.has("-fx") || args.has("-gS") || args.has("-pS") {
        convert_shared(args, images, host)
    } else {
        convert_each(args, images, host)
    }
}

#[doc(alias = "run_individual")]
fn convert_each(args: &Args, images: &[String], host: &mut dyn Host) -> Result {
    log!(host, Status, "Individual runs.\n");
    let mut shared = Shared::default();
    for image in images {
        log!(host, Status, "Input file {image}\n");
        let source = load(image, host)?;
        let converted = parse(image, source, args, &mut shared, host)
            .and_then(|mut job| run(&mut job, &mut shared, host));
        if converted.is_err() {
            log!(host, Error, "Conversion failed for {image} :( \n");
            return converted;
        }
    }
    Ok(())
}

#[doc(alias = "run_shared")]
fn convert_shared(args: &Args, images: &[String], host: &mut dyn Host) -> Result {
    log!(host, Status, "Shared-data run.\n");
    let mut shared = Shared::default();

    // The options for the shared data can depend on the first image.
    let options = match load(&images[0], host) {
        Ok(source) => Options::for_bitmap(&source),
        Err(_) => Options::default(),
    };
    let mut settings = Settings {
        options,
        ..Settings::default()
    };
    settings.parse(args, &mut shared, host)?;
    if settings.options.gfx_shared {
        load_tileset(&mut shared, host);
    }
    if settings.options.palette_shared {
        settings.parse_shared(args, &mut shared, host)?;
        load_palette(&settings, &mut shared, host);
    }

    let mut gfx_shared = false;
    for image in images {
        log!(host, Status, "Input file {image}\n");
        gfx_shared = false;
        let Ok(source) = load(image, host) else {
            continue;
        };
        let mut job = parse(image, source, args, &mut shared, host)?;
        let options = &mut job.options;
        gfx_shared = options.gfx_shared;
        if options.gfx_shared {
            options.gfx.mode = options.gfx.mode.without_output();
        }
        if options.palette_shared || options.gfx_shared {
            options.palette.mode = options.palette.mode.without_output();
        }
        if run(&mut job, &mut shared, host).is_err() {
            log!(host, Error, "Conversion failed at {image} :( \n");
            return Err(Failed);
        }
    }
    if gfx_shared {
        save_tileset(&shared, host);
    }

    let mut settings = Settings::default();
    settings.parse_shared(args, &mut shared, host)?;
    let options = &mut settings.options;
    if !options.gfx_shared {
        options.gfx.mode = options.gfx.mode.without_output();
    }
    if options.palette_shared {
        options.palette_start = 0;
        options.palette_end = shared.palette.as_ref().map_or(0, Vec::len) as i32;
    } else if !options.gfx_shared {
        options.palette.mode = options.palette.mode.without_output();
    }
    run_shared(settings.options, images[0].clone(), &shared, host)?;
    log!(host, Status, "Conversion finished.\n");
    Ok(())
}

#[doc(alias = "run_prep")]
fn load(path: &str, host: &mut dyn Host) -> Result<Bitmap> {
    read_image(path, host).ok_or_else(|| {
        log!(host, Error, "\"{path}\" not found or can't be read.\n");
        Failed
    })
}

fn read_image(path: &str, host: &mut dyn Host) -> Option<Bitmap> {
    let format = Format::from_path(path)?;
    format.decode(&host.read(path)?)
}

fn parse(
    path: &str,
    source: Bitmap,
    args: &Args,
    shared: &mut Shared,
    host: &mut dyn Host,
) -> Result<Job> {
    let mut settings = Settings {
        options: Options::for_bitmap(&source),
        ..Settings::default()
    };
    settings.parse(args, shared, host)?;
    Ok(Job {
        source_path: path.to_owned(),
        source,
        target_path: settings.target_path,
        symbol: settings.symbol,
        options: settings.options,
    })
}

/// Reads the external tileset. It is no error if there is none.
#[doc(alias = "grit_load_ext_tiles")]
fn load_tileset(shared: &mut Shared, host: &mut dyn Host) {
    log!(host, Status, "Loading tile file.\n");
    let Some(path) = &shared.tileset_path else {
        log!(host, Warning, "  No tilefile path. Tilefile load failed.\n");
        return;
    };
    let Some(mut tileset) = read_image(path, host) else {
        log!(host, Warning, "  Can't load tile file \"{path}\".\n");
        return;
    };
    if tileset.depth() < 8 {
        log!(
            host,
            Warning,
            "  External tileset bpp < 8. Converting to 8.\n"
        );
        tileset = tileset.to_8bpp(host.quantize()).unwrap_or(tileset);
    }
    log!(host, Status, "  External tileset `{path}' loaded\n");
    shared.tileset = Some(tileset);
}

#[doc(alias = "grit_save_ext_tiles")]
fn save_tileset(shared: &Shared, host: &mut dyn Host) {
    let path = shared.tileset_path.as_deref();
    log!(
        host,
        Status,
        "Saving tile file: `{}'.\n",
        path.unwrap_or("(null)")
    );
    let Some(tileset) = &shared.tileset else {
        return;
    };
    let Some(path) = path else {
        log!(host, Warning, "  No tilefile path. Tilefile save failed.\n");
        return;
    };
    let file = Format::from_path(path).and_then(|format| format.encode(tileset));
    if !file.is_some_and(|file| host.write(path, &file).is_ok()) {
        log!(host, Warning, "  Can't save tiles to `{path}'");
    }
}

/// Reads the shared palette of an earlier run.
#[doc(alias = "grit_load_shared_pal")]
fn load_palette(settings: &Settings, shared: &mut Shared, host: &mut dyn Host) {
    log!(host, Status, "Loading shared palette.\n");
    let extension = settings.options.file_type.extension();
    let path = path::with_extension(&shared.target_path, extension);
    match host.read(&path) {
        Some(file) => shared.load_palette(&file, host),
        None => log!(
            host,
            Warning,
            "\tShared palette ({path}) does not yet exist.\n"
        ),
    }
}

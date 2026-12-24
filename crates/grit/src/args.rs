// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn, gauauu

//! Finding options on the command line and in option files.
//!
//! An option is found by its first characters, and the value follows directly
//! or as the next argument. `-pn16` and `-pn 16` are the same.

use libgrit::path;

/// All arguments without the name of the program.
#[derive(Debug)]
pub struct Args(Vec<String>);

impl Args {
    /// Adds the options of a file, which is `-ff` or lies next to the first
    /// image.
    #[doc(alias = "args_gather")]
    pub fn new(line: Vec<String>, read: impl FnOnce(&str) -> Option<Vec<u8>>) -> Self {
        let mut args = Self(line);
        let first = args.0.first().map_or("", String::as_str);
        let default = path::with_extension(first, "grit");
        let Some(file) = read(args.text("-ff", &default)) else {
            return args;
        };

        let file = String::from_utf8_lossy(&file);
        let words = file
            .lines()
            .flat_map(|line| line.split('#').next())
            .flat_map(|line| line.split([' ', '\t', '\r']))
            .filter(|word| !word.is_empty());
        let mut images: Vec<String> = words.map(str::to_owned).collect();
        let is_option = |arg: &String| arg.starts_with('-');
        let options = images.iter().position(is_option).unwrap_or(images.len());
        let options = images.split_off(options);

        let end = args.0.iter().position(is_option).unwrap_or(args.0.len());
        args.0.splice(end..end, images);
        args.0.extend(options);
        args
    }

    /// The images, which come before the first option.
    pub fn images(&self) -> Vec<String> {
        let images = self.0.iter().take_while(|arg| !arg.starts_with('-'));
        images.cloned().collect()
    }

    #[doc(alias = "cli_bool")]
    pub fn has(&self, key: &str) -> bool {
        self.0.iter().any(|arg| arg.starts_with(key))
    }

    fn value(&self, key: &str) -> Option<&str> {
        let position = self.0.iter().position(|arg| arg.starts_with(key))?;
        match &self.0[position][key.len()..] {
            "" => self.0.get(position + 1).map(String::as_str),
            value => Some(value),
        }
    }

    #[doc(alias = "cli_str")]
    pub fn text<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.value(key).unwrap_or(default)
    }

    /// The number behind a key. Everything that is no number counts as 0.
    #[doc(alias = "cli_int")]
    pub fn number(&self, key: &str) -> Option<i32> {
        self.value(key).map(|text| parse_number(text, 0).0 as i32)
    }
}

/// Reads a number like `strtoul`, and returns the text behind it. With the base
/// 0, the text decides between decimal, hexadecimal and octal.
#[doc(alias = "strtoul")]
pub fn parse_number(text: &str, mut base: u32) -> (u64, &str) {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\x0B', '\x0C', '\r']);
    let (negative, unsigned) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let mut digits = unsigned;
    if matches!(base, 0 | 16)
        && let Some(rest) = unsigned
            .strip_prefix("0x")
            .or_else(|| unsigned.strip_prefix("0X"))
        && rest.starts_with(|c: char| c.is_ascii_hexdigit())
    {
        (base, digits) = (16, rest);
    } else if base == 0 {
        base = if unsigned.starts_with('0') { 8 } else { 10 };
    }

    let end = digits
        .find(|c: char| !c.is_digit(base))
        .unwrap_or(digits.len());
    if end == 0 {
        return (0, text);
    }
    let number = match u64::from_str_radix(&digits[..end], base) {
        Ok(number) if negative => number.wrapping_neg(),
        Ok(number) => number,
        Err(_) => u64::MAX,
    };
    (number, &digits[end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str, file: Option<&str>) -> Args {
        let line = line.split(' ').map(str::to_owned).collect();
        Args::new(line, |_| file.map(|file| file.as_bytes().to_vec()))
    }

    #[test]
    fn values() {
        let args = args("a.png -pn16 -ps 0x10 -gT -o", None);
        assert_eq!(args.number("-pn"), Some(16));
        assert_eq!(args.number("-ps"), Some(16));
        assert_eq!(args.number("-pe"), None);
        assert_eq!(args.text("-gT", "x"), "-o");
        assert_eq!(args.text("-o", "x"), "x");
        assert!(args.has("-p") && !args.has("-m"));
    }

    #[test]
    fn option_files() {
        let file = "b.png # more\nc.png\t-gB4\r\n\n-ftb # -p!\n d";
        let args = args("a.png -gb", Some(file));
        assert_eq!(args.images(), ["a.png", "b.png", "c.png"]);
        assert_eq!(args.0[3..], ["-gb", "-gB4", "-ftb", "d"]);
    }

    #[test]
    fn name_of_the_option_file() {
        for (line, expected) in [("a.b.png -gb", "a.b.grit"), ("a.png -ff x.y", "x.y")] {
            let line = line.split(' ').map(str::to_owned).collect();
            Args::new(line, |path| {
                assert_eq!(path, expected);
                None
            });
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(parse_number(" 12x", 0), (12, "x"));
        assert_eq!(parse_number("0x1Fg", 0), (31, "g"));
        assert_eq!(parse_number("010", 0), (8, ""));
        assert_eq!(parse_number("0x", 0), (0, "x"));
        assert_eq!(parse_number("-1", 0), (u64::MAX, ""));
        assert_eq!(parse_number("99999999999999999999", 0), (u64::MAX, ""));
        assert_eq!(parse_number("-", 0), (0, "-"));
        assert_eq!(parse_number("FF00FF", 16), (0xFF00FF, ""));
    }
}

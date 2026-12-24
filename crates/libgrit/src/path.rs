// SPDX-License-Identifier: MIT
// Copyright (c) 2005-2010 J Vijn

//! Parts of paths and names for symbols.

/// The part behind the last slash.
#[doc(alias = "path_get_name")]
pub fn name(path: &str) -> &str {
    path.rfind('/').map_or(path, |slash| &path[slash + 1..])
}

/// The part behind the last dot of the name.
#[doc(alias = "path_get_ext")]
pub fn extension(path: &str) -> Option<&str> {
    let name = name(path);
    name.rfind('.').map(|dot| &name[dot + 1..])
}

/// The name without its extension.
#[doc(alias = "path_get_title")]
pub fn title(path: &str) -> &str {
    let name = name(path);
    name.rfind('.').map_or(name, |dot| &name[..dot])
}

/// Replaces the extension. An empty one removes it.
#[doc(alias = "path_repl_ext")]
pub fn with_extension(path: &str, new: &str) -> String {
    let base = match extension(path) {
        Some(old) => &path[..path.len() - old.len() - 1],
        None => path,
    };
    if new.is_empty() {
        base.to_owned()
    } else {
        format!("{base}.{new}")
    }
}

/// Turns backslashes into slashes. A path ends at a colon.
#[doc(alias = "path_fix_sep")]
pub fn fix_separators(path: &str) -> String {
    path.split(':')
        .next()
        .unwrap_or_default()
        .replace('\\', "/")
}

/// Makes a name for C and assembler. Wrong characters turn into underscores, one
/// for each byte, and so does a digit at the start.
#[doc(alias = "str_fix_ident")]
pub fn identifier(name: &str) -> String {
    let mut bytes = name.bytes();
    let first = bytes.next().filter(u8::is_ascii_alphabetic);
    let rest = bytes.map(|byte| {
        if byte.is_ascii_alphanumeric() {
            char::from(byte)
        } else {
            '_'
        }
    });
    std::iter::once(first.map_or('_', char::from))
        .chain(rest)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts() {
        assert_eq!(name("a/b.c/d.e.f"), "d.e.f");
        assert_eq!(extension("a/b.c/d.e.f"), Some("f"));
        assert_eq!(extension("a.b/c"), None);
        assert_eq!(title("a/b.c/d.e.f"), "d.e");
        assert_eq!(title(".hidden"), "");
    }

    #[test]
    fn extensions() {
        assert_eq!(with_extension("a.b/c", "s"), "a.b/c.s");
        assert_eq!(with_extension("a.b/c.png", "img.bin"), "a.b/c.img.bin");
        assert_eq!(with_extension("a.b/c.d.png", ""), "a.b/c.d");
        assert_eq!(with_extension("", "s"), ".s");
    }

    #[test]
    fn separators() {
        assert_eq!(fix_separators("a\\b/c.png"), "a/b/c.png");
        assert_eq!(fix_separators("a:b"), "a");
    }

    #[test]
    fn identifiers() {
        assert_eq!(identifier("my file-2"), "my_file_2");
        assert_eq!(identifier("2nd"), "_nd");
        assert_eq!(identifier("a\u{e9}"), "a__");
        assert_eq!(identifier(""), "_");
    }
}

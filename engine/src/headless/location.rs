//! Reads a path as typed on a command line or sent by a model. Text only: the disk
//! is never asked.

/// The disk a path is on.
#[derive(Debug, PartialEq)]
pub enum Drive {
    /// Upper case.
    Letter(char),
    /// A volume id, `\\?\Volume{...}\`.
    Volume(String),
}

#[derive(Debug, PartialEq)]
pub struct Location {
    pub drive: Drive,
    /// Folder names below the disk's top level.
    pub names: Vec<String>,
}

const NETWORK: &str = "Network and device paths aren't scanned. Give a path on a local disk, \
                       such as C:\\Users.";

/// Splits `C:\...` after the colon.
fn letter(path: &str) -> Option<(Drive, &str)> {
    let mut chars = path.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    let rest = chars.as_str().strip_prefix(':')?;
    Some((Drive::Letter(letter.to_ascii_uppercase()), rest))
}

pub fn parse(text: &str) -> Result<Location, String> {
    // Windows reads `"C:\"` as `C:"`: the backslash escapes the quote.
    let path = text.trim_matches('"').replace('/', "\\");
    let not_full = || {
        format!(
            "`{text}` is not a full path. Give one that starts with a drive, such as C:\\Users."
        )
    };
    let (drive, rest) = if let Some(long) = path.strip_prefix(r"\\?\") {
        let volume = long
            .get(..7)
            .is_some_and(|start| start.eq_ignore_ascii_case("Volume{"));
        match long.find('}') {
            Some(end) if volume => {
                let (id, rest) = long.split_at(end + 1);
                (Drive::Volume(format!(r"\\?\{id}\")), rest)
            }
            _ => letter(long).ok_or(NETWORK)?,
        }
    } else if path.starts_with(r"\\") {
        return Err(NETWORK.into());
    } else {
        letter(&path).ok_or_else(not_full)?
    };
    // `C:Users` means a folder relative to the current one.
    if !rest.is_empty() && !rest.starts_with('\\') {
        return Err(not_full());
    }
    let mut names = Vec::new();
    for name in rest.split('\\') {
        match name {
            "" | "." => {}
            ".." => return Err("`..` isn't allowed. Give the full path of the folder.".into()),
            _ => names.push(name.to_owned()),
        }
    }
    Ok(Location { drive, names })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(drive: Drive, names: &[&str]) -> Location {
        Location {
            drive,
            names: names.iter().map(|&name| name.to_owned()).collect(),
        }
    }

    #[test]
    fn accepts_the_ways_a_path_is_written() {
        for text in [
            r"C:\Users",
            r"C:\Users\",
            r"c:/Users/",
            r#"C:\Users""#,
            r#""C:\Users""#,
            r"\\?\C:\Users",
            r"C:\.\Users\\",
        ] {
            assert_eq!(
                parse(text),
                Ok(on(Drive::Letter('C'), &["Users"])),
                "{text}"
            );
        }
        for text in ["C:", "c:\\", "C:\"", "C:/"] {
            assert_eq!(parse(text), Ok(on(Drive::Letter('C'), &[])), "{text}");
        }
        let id = r"\\?\Volume{1234-abcd}\";
        assert_eq!(parse(id), Ok(on(Drive::Volume(id.into()), &[])));
        assert_eq!(
            parse(r"\\?\Volume{1234-abcd}\a b\é"),
            Ok(on(Drive::Volume(id.into()), &["a b", "é"]))
        );
    }

    #[test]
    fn rejects_what_is_not_a_full_local_path() {
        for text in [
            "", "Users", r"\Users", r".\Users", "C:Users", "é:\\", "1:\\",
        ] {
            assert!(parse(text).unwrap_err().contains("full path"), "{text}");
        }
        for text in [
            r"\\server\share",
            "//server/share",
            r"\\?\UNC\server\share",
            r"\\.\C:",
        ] {
            assert!(parse(text).unwrap_err().contains("Network"), "{text}");
        }
        assert!(parse(r"C:\Users\..\Windows").unwrap_err().contains(".."));
    }
}

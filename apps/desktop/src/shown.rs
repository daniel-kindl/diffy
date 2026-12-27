//! Paths as the person knows them. On Windows, a canonical path starts with `\\?\`.
//! Diffy keeps it in its keys and in the stored sessions and reviews, and leaves it
//! out of each text that it shows.

use serde::Serializer;

/// The text, with each Windows path in its usual form.
pub fn shown(text: &str) -> String {
    if cfg!(windows) {
        without_verbatim(text)
    } else {
        // The same characters can be a part of a name here.
        text.to_owned()
    }
}

/// Serialize a text for the page as `shown` gives it.
pub fn serialize<S: Serializer>(text: &str, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&shown(text))
}

/// The same for a text that can be missing.
pub fn serialize_some<S: Serializer>(text: &Option<String>, to: S) -> Result<S::Ok, S::Error> {
    match text {
        Some(text) => to.serialize_some(&shown(text)),
        None => to.serialize_none(),
    }
}

/// What the page gets has no canonical Windows path. This can fail on Windows only.
#[cfg(test)]
pub fn assert_shown(answer: &impl serde::Serialize) {
    let json = serde_json::to_string(answer).unwrap();
    assert!(!json.contains(r"\\\\?\\"), "{json}");
}

fn without_verbatim(text: &str) -> String {
    const PREFIX: &str = r"\\?\";
    let text = text.replace(r"\\?\UNC\", r"\\");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find(PREFIX) {
        let after = &rest[at + PREFIX.len()..];
        out.push_str(&rest[..at]);
        // Another kind of path, such as a volume with no letter, needs its prefix.
        if !matches!(after.as_bytes(), [d, b':', b'\\', ..] if d.is_ascii_alphabetic()) {
            out.push_str(PREFIX);
        }
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_path_has_its_usual_form() {
        for (canonical, usual) in [
            (r"\\?\C:\work\a.txt", r"C:\work\a.txt"),
            (r"\\?\UNC\server\share\a", r"\\server\share\a"),
            (r"No file: \\?\d:\b", r"No file: d:\b"),
            (r"\\?\C:\a: \\?\C:\b is gone", r"C:\a: C:\b is gone"),
            (r"\\?\Volume{1}\a", r"\\?\Volume{1}\a"),
            (r"C:\work", r"C:\work"),
            ("/home/me/ä", "/home/me/ä"),
            ("", ""),
        ] {
            assert_eq!(without_verbatim(canonical), usual);
        }
    }

    #[test]
    fn only_windows_changes_a_text() {
        let name = r"/work/\\?\C:\a";
        assert_eq!(shown(name) == name, cfg!(not(windows)));
    }
}

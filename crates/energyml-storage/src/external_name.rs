//! Which file names **written in a document** may reach the file system.
//!
//! A package names its data files, and whoever wrote the package chose those
//! names. The specification asks for a bare file name beside the package (EPC
//! §3.2.3); a path to another machine, or to a device, is something else: on
//! some systems merely asking whether such a path exists opens a connection to
//! that machine, or a device. Opening a received package must not do that.
//!
//! So this is the one door a name from a document goes through before it is
//! tested, opened or joined to a folder (ADR-0057). It looks at the **text**
//! only: no disk, no `cfg` on the system, the same answer everywhere. A package
//! judged harmless on one system must not become harmful on the next.
//!
//! What the **caller** says is not judged here: a path pinned, offered or given
//! as the package's folder is a person's own choice, on a share or not.
//!
//! What is refused:
//!
//! - a path that begins with two separators, in any mix of `/` and `\` (RFC 8089
//!   appendix E.3 describes these UNC names), the `?` and `.` namespaces included;
//! - a `file:` URI whose host is neither empty nor `localhost` (RFC 8089 section
//!   2), or whose path is one of the above;
//! - a name whose last segment is a device name reserved by Windows, with or
//!   without an extension;
//! - any of these once the percent-escapes are undone, several times over.
//!
//! What is not: a relative name, a local absolute path, a drive letter, whatever
//! that letter is mapped to.

use std::fmt;
use std::path::PathBuf;

use crate::backend::bare_name;
use crate::error::ExternalDataReason;

/// How many times the percent-escapes of a name are undone to judge it.
///
/// The lookup undoes them once. The rest is for a name that another reader, or a
/// URI library in front of this one, decodes again. Bounded, because every round
/// reads the whole name.
const DECODINGS: usize = 3;

/// Why a name written in a document is not followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NameRefusal {
    /// It names a place on another machine.
    OtherMachine,
    /// It names a device rather than a file.
    Device,
}

impl fmt::Display for NameRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OtherMachine => "names a place on another machine",
            Self::Device => "names a device or a device path, not a plain file",
        })
    }
}

/// Why this name, **written in a document**, must not reach the file system;
/// `None` when it may.
///
/// Pure text: nothing is opened, tested or resolved. A caller that takes a file
/// name out of a document and opens it itself asks this first.
///
/// ```
/// use energyml_storage::external_name::{NameRefusal, refusal};
///
/// assert_eq!(refusal("model.h5"), None);
/// assert_eq!(refusal("/data/model.h5"), None);
/// assert_eq!(refusal("//server/share/model.h5"), Some(NameRefusal::OtherMachine));
/// ```
pub fn refusal(name: &str) -> Option<NameRefusal> {
    readings(name).find_map(|text| judge(&text))
}

/// Where a part of a package goes **under a folder** when it is written out:
/// its name as a relative path, or `None` when the name would leave the folder.
///
/// The name of a part comes from the archive, so it is a name from a document
/// like the others, and here it decides where bytes are *written*. Every segment
/// has to be a plain file name: no `..`, no drive, no stream, no device, and the
/// whole must not be a name [`refusal`] turns down.
pub fn path_under_folder(part: &str) -> Option<PathBuf> {
    if refusal(part).is_some() {
        return None;
    }
    let mut path = PathBuf::new();
    for segment in part.trim_start_matches('/').split(['/', '\\']) {
        if !is_plain_file_name(segment) {
            return None;
        }
        path.push(segment);
    }
    Some(path)
}

/// Why nothing was found under this name: it was refused, or it is not there.
pub(crate) fn absence(name: &str) -> ExternalDataReason {
    match refusal(name) {
        Some(why) => ExternalDataReason::RefusedName {
            name: name.to_string(),
            why,
        },
        None => ExternalDataReason::FileMissing,
    }
}

/// The bare file name at the end of a **refused** name, when it is one that can
/// be looked for beside the package.
///
/// The numbers are usually there under that name: a package made on a share and
/// sent with its data file. The first reading of the name that ends in a plain
/// file name gives it, so an escaped separator does not hide it.
pub(crate) fn bare_of_refused(name: &str) -> Option<String> {
    readings(name)
        .map(|text| bare_name(&text).to_string())
        .find(|bare| is_plain_file_name(bare))
}

/// The name as written, then with its percent-escapes undone, again and again
/// while that changes it.
fn readings(name: &str) -> impl Iterator<Item = String> {
    std::iter::successors(Some(name.to_string()), |text| {
        crate::percent::decode(text).filter(|decoded| decoded != text)
    })
    .take(1 + DECODINGS)
}

/// Whether a segment is a file name and nothing more: no separator, no drive or
/// stream, no step out of the folder, nothing [`refusal`] turns down.
fn is_plain_file_name(segment: &str) -> bool {
    // Trailing dots and spaces are dropped by Windows, so `.. ` climbs like `..`.
    !segment.trim_end_matches(['.', ' ']).is_empty()
        && !segment.contains(['/', '\\', ':', '\0'])
        && refusal(segment).is_none()
}

/// One reading of the name.
fn judge(text: &str) -> Option<NameRefusal> {
    // Blanks in front are dropped by whoever trims a URI before using it.
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || c.is_control());
    let path = text.replace('\\', "/");
    match path.get(..5) {
        Some(scheme) if scheme.eq_ignore_ascii_case("file:") => judge_file_uri(&path[5..]),
        _ => judge_path(&path),
    }
}

/// What follows `file:`, its separators already `/` (RFC 8089 section 2:
/// `file://host/path`, `file:///path` or `file:/path`).
fn judge_file_uri(rest: &str) -> Option<NameRefusal> {
    let Some(after) = rest.strip_prefix("//") else {
        return judge_path(rest);
    };
    let (host, path) = after.split_at(after.find('/').unwrap_or(after.len()));
    // `file://C:/x.h5` is a common misspelling of `file:///C:/x.h5`: the "host"
    // is a drive (RFC 8089 appendix E.2 lists its spellings).
    let drive = matches!(host.as_bytes(), [letter, b':' | b'|'] if letter.is_ascii_alphabetic());
    if !(host.is_empty() || drive || host.eq_ignore_ascii_case("localhost")) {
        return Some(NameRefusal::OtherMachine);
    }
    judge_path(path)
}

/// A path whose separators are all `/`.
fn judge_path(path: &str) -> Option<NameRefusal> {
    if let Some(rest) = ["//?/", "//./", "/??/"]
        .iter()
        .find_map(|prefix| path.strip_prefix(*prefix))
    {
        let to_a_machine = rest
            .get(..4)
            .is_some_and(|start| start.eq_ignore_ascii_case("unc/"));
        return Some(if to_a_machine {
            NameRefusal::OtherMachine
        } else {
            NameRefusal::Device
        });
    }
    if path.starts_with("//") {
        return Some(NameRefusal::OtherMachine);
    }
    names_a_device(path).then_some(NameRefusal::Device)
}

/// Whether the last segment is a device name reserved by Windows ("Naming Files,
/// Paths, and Namespaces"): the name alone, or followed by an extension.
fn names_a_device(path: &str) -> bool {
    let last = bare_name(path);
    let last = match last.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() => &last[2..],
        _ => last,
    };
    let stem = last
        .split(['.', ':'])
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let port = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    port.is_some_and(|number| {
        let mut digits = number.chars();
        matches!(
            (digits.next(), digits.next()),
            (Some('1'..='9' | '¹' | '²' | '³'), None)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_on_another_machine_is_refused_in_every_spelling() {
        for name in [
            r"\\server.invalid\share\x.h5",
            "//server.invalid/share/x.h5",
            r"\/server.invalid/share\x.h5",
            r"/\server.invalid\share\x.h5",
            r"\\?\UNC\server.invalid\share\x.h5",
            r"\\.\unc\server.invalid\share\x.h5",
            r"\??\UNC\server.invalid\share\x.h5",
            " //server.invalid/share/x.h5",
            "file://server.invalid/share/x.h5",
            "FILE://server.invalid/share/x.h5",
            r"file:\\server.invalid\share\x.h5",
            "file:////server.invalid/share/x.h5",
            "file://localhost//server.invalid/share/x.h5",
        ] {
            assert_eq!(refusal(name), Some(NameRefusal::OtherMachine), "`{name}`");
        }
        // Break it: drop the `replace` in `judge`, the `//` test in `judge_path`
        // or the host test in `judge_file_uri`.
    }

    #[test]
    fn escapes_do_not_hide_it() {
        for name in [
            "%5C%5Cserver.invalid%5Cshare%5Cx.h5",
            "%5c%5cserver.invalid/share/x.h5",
            "%2F%2Fserver.invalid%2Fshare%2Fx.h5",
            "/%5Cserver.invalid/share/x.h5",
            "%255C%255Cserver.invalid%255Cshare%255Cx.h5",
            "file:///%5C%5Cserver.invalid%5Cshare%5Cx.h5",
            "%66ile://server.invalid/share/x.h5",
        ] {
            assert_eq!(refusal(name), Some(NameRefusal::OtherMachine), "`{name}`");
        }
        // Break it: judge the name as written only, or once decoded only.
    }

    #[test]
    fn a_device_is_refused() {
        for name in [
            r"\\.\COM1",
            r"\\.\pipe\x",
            r"\\?\C:\data\x.h5",
            "NUL",
            "data/con.h5",
            r"C:\data\Aux.h5",
            "C:prn",
            "lpt1 .h5",
            "COM²",
            "nul:",
        ] {
            assert_eq!(refusal(name), Some(NameRefusal::Device), "`{name}`");
        }
        // Break it: drop the call to `names_a_device`, or its cut at the dot.
    }

    #[test]
    fn a_local_name_is_not_refused() {
        for name in [
            "",
            "x.h5",
            "sub/x.h5",
            r"sub\x.h5",
            "../x.h5",
            "sub//x.h5",
            "/home/user/x.h5",
            r"C:\data\x.h5",
            "C:/data/x.h5",
            r"N:\projects\x.h5",
            "A%20B.h5",
            "100%.h5",
            "file:x.h5",
            "file:/data/x.h5",
            "file:///data/x.h5",
            "file:///C:/data/x.h5",
            "file://C:/data/x.h5",
            "file://localhost/data/x.h5",
            "https://server.invalid/x.h5",
            "console.h5",
            "com10.h5",
            "COM.h5",
            "nullable.h5",
            "é.h5",
        ] {
            assert_eq!(refusal(name), None, "`{name}`");
        }
        // Break it: refuse every absolute path, or compare the start of the stem
        // instead of the whole of it.
    }

    #[test]
    fn many_layers_of_escapes_are_read_a_bounded_number_of_times() {
        // `%25` undone once is `%`, so this name has as many layers as it has `25`.
        let name = format!("%{}41.h5", "25".repeat(10_000));
        assert_eq!(readings(&name).count(), 1 + DECODINGS);
        // Break it: drop the `take` in `readings`.
    }

    #[test]
    fn a_refused_name_still_gives_the_name_to_look_for_beside_the_package() {
        for (name, bare) in [
            (r"\\server.invalid\share\x.h5", Some("x.h5")),
            ("%5C%5Cserver.invalid%5Cshare%5Cx.h5", Some("x.h5")),
            ("file://server.invalid/share/x.h5", Some("x.h5")),
            ("//server.invalid/share/nul.h5", None),
            ("//server.invalid/share/..", None),
            ("//server.invalid/share/", None),
            (r"\\server.invalid\share\C:x.h5", None),
        ] {
            assert_eq!(bare_of_refused(name).as_deref(), bare, "`{name}`");
        }
        // Break it: return the last segment without asking `is_plain_file_name`.
    }

    #[test]
    fn a_part_is_written_under_the_folder_or_not_at_all() {
        let inside: PathBuf = ["namespace_eml23", "x.xml"].iter().collect();
        assert_eq!(path_under_folder("namespace_eml23/x.xml"), Some(inside.clone()));
        assert_eq!(path_under_folder("/namespace_eml23/x.xml"), Some(inside));
        for part in [
            "//server.invalid/share/x.xml",
            r"\\server.invalid\share\x.xml",
            "../x.xml",
            r"a\..\..\x.xml",
            "a/.. /x.xml",
            "C:/x.xml",
            r"\x.xml",
            "a//x.xml",
            "a/",
            "",
        ] {
            assert_eq!(path_under_folder(part), None, "`{part}`");
        }
        // Break it: push every segment without asking `is_plain_file_name`.
    }
}

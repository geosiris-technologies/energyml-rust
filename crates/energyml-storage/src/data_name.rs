//! The name a package gives a data file, from where the two are.
//!
//! EPC v1.1 section 3.2.3.1 (p. 13) puts in the relationship file an entry "with
//! the attribute "Target" set to its relative file name", and recommends the file
//! "in the same location as the EPC file"; the `URI` of an eml 2.3 array part
//! "should follow the corresponding rel entry URI syntax" (Common Technical
//! Reference Guide v2.3, section 17.5, p. 405). So the name is **relative to the
//! folder of the package**, its separators `/` on every system (ADR-0059).
//!
//! Text and paths only: nothing here looks at the disk, and a path to another
//! machine is not reached by asking how it would be written.

use std::path::{Component, Path, PathBuf, Prefix};

/// Where a file is, seen from the folder of a package, with the name that says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Seen {
    /// In the folder or under it: `model.h5`, `data/model.h5`.
    Inside(String),
    /// Outside, on the same volume: `../data/model.h5`.
    Above(String),
    /// On another volume: only an absolute path says it.
    Apart(String),
}

/// How a file is seen from a folder; `None` when its name is not text (UTF-8), or
/// when it is the folder itself.
pub(crate) fn seen_from(folder: &Path, file: &Path) -> Option<Seen> {
    let (folder, file) = (plain(folder), plain(file));
    let from: Vec<Component<'_>> = folder.components().collect();
    let to: Vec<Component<'_>> = file.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| same(a, b)).count();
    let rest = spelled(&to[shared..])?;
    Some(match shared {
        0 => Seen::Apart(rest),
        all if all == from.len() => Seen::Inside(rest),
        some => Seen::Above(format!("{}{rest}", "../".repeat(from.len() - some))),
    })
}

/// The absolute path of a file, as text with `/`.
pub(crate) fn absolute(file: &Path) -> Option<String> {
    let file = plain(file);
    let steps: Vec<Component<'_>> = file.components().collect();
    spelled(&steps)
}

/// Whether two steps of a path are the same one. Windows does not tell the case
/// apart, and a folder is often typed in another one.
fn same(a: &Component<'_>, b: &Component<'_>) -> bool {
    a == b || (cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
}

/// The path made absolute, without `.` nor `..`, and without the `\\?\` that
/// Windows puts before a long path and that no package should carry.
fn plain(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for step in path.components() {
        match step {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::VerbatimDisk(letter) => out.push(format!("{}:", char::from(letter))),
                Prefix::VerbatimUNC(server, share) => out.push(format!(
                    r"\\{}\{}",
                    server.to_string_lossy(),
                    share.to_string_lossy()
                )),
                _ => out.push(prefix.as_os_str()),
            },
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::Normal(_) => out.push(step.as_os_str()),
        }
    }
    out
}

/// These steps written with `/`; `None` when one is not text, or there is none.
fn spelled(steps: &[Component<'_>]) -> Option<String> {
    let mut text = String::new();
    for step in steps {
        if *step == Component::RootDir {
            text.push('/');
            continue;
        }
        if !text.is_empty() && !text.ends_with('/') {
            text.push('/');
        }
        let written = step.as_os_str().to_str()?;
        match step {
            Component::Prefix(_) => text.push_str(&written.replace('\\', "/")),
            _ => text.push_str(written),
        }
    }
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder that need not exist, absolute on every system.
    fn home() -> PathBuf {
        std::env::temp_dir().join("no-such-folder-of-this-test")
    }

    #[test]
    fn a_file_under_the_folder_has_a_relative_name_with_slashes() {
        let folder = home().join("project");
        for (file, name) in [
            (folder.join("model.h5"), "model.h5"),
            (folder.join("data").join("model.h5"), "data/model.h5"),
            (folder.join("data").join("..").join("A B.h5"), "A B.h5"),
        ] {
            assert_eq!(
                seen_from(&folder, &file),
                Some(Seen::Inside(name.to_string())),
                "{}",
                file.display()
            );
        }
        // Break it: join the steps with the separator of the system.
    }

    #[test]
    fn a_file_outside_climbs_and_says_it_is_outside() {
        let folder = home().join("project").join("epc");
        for (file, name) in [
            (home().join("project").join("data").join("x.h5"), "../data/x.h5"),
            // A folder whose name begins like the other is another folder.
            (home().join("project").join("epc2").join("x.h5"), "../epc2/x.h5"),
        ] {
            assert_eq!(
                seen_from(&folder, &file),
                Some(Seen::Above(name.to_string())),
                "{}",
                file.display()
            );
        }
        // Break it: compare the paths as text.
    }

    #[cfg(windows)]
    #[test]
    fn another_volume_is_apart_and_the_long_form_is_not_written() {
        let folder = Path::new(r"C:\project");
        for (file, seen) in [
            (r"N:\data\x.h5", Seen::Apart("N:/data/x.h5".to_string())),
            (r"\\?\c:\PROJECT\x.h5", Seen::Inside("x.h5".to_string())),
            (
                r"\\server.invalid\share\x.h5",
                Seen::Apart("//server.invalid/share/x.h5".to_string()),
            ),
        ] {
            assert_eq!(seen_from(folder, Path::new(file)), Some(seen), "`{file}`");
        }
        // Break it: keep the prefix as it is in `plain`, or its case in `same`.
    }
}

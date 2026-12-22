//! `energyml h5` - where each array's numbers really are, and - with `--fix` - a
//! package that says so.
//!
//! The reading side is permissive on purpose: a renamed package still reads,
//! because the search opens the files beside it and asks which one holds the
//! dataset. That is the right behaviour and it has a cost - **every reader
//! pays for the search, every time**, and every reader that is not this one
//! simply fails. So this command exists to write the answer down: run it once
//! after renaming, and the package is ordinary again.
//!
//! It is also the answer to "which file is this reading, actually", which is a
//! question a permissive reader has a duty to be able to answer plainly.
//!
//! **No decision here.** The survey, the plan, the rewrite and the verdict are
//! `energyml_storage::repair`'s; this module asks, prints and chooses the exit code.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use energyml_storage::repair::{self, PlanOptions, Repair, Row, UnopenedFile};
use energyml_storage::{ArrayPointers, EpcStore};

use crate::{Modes, open};

#[derive(clap::Args)]
pub struct H5Args {
    /// The EPC file.
    pub file: PathBuf,
    /// Write a package whose declarations name the files the search found.
    ///
    /// The point of the whole exercise: a package that has been renamed reads
    /// anyway, but every reader after you pays for the search. This writes the
    /// answer down once.
    ///
    /// The names are relative to the folder of the package. When several files
    /// hold the same arrays, the fix is refused: designate one with `--h5`.
    #[arg(long, value_name = "OUT.epc")]
    pub fix: Option<PathBuf>,
    /// With `--fix`: also name a data file that is outside the folder of the package.
    ///
    /// By a path that climbs (`../data/x.h5`) on the same volume, by an absolute one
    /// otherwise. Such a name may lead nowhere on another computer. Without this
    /// option the name is left as it is, and the command says so.
    #[arg(long, requires = "fix")]
    pub outside: bool,
    /// Ask for a path for every file the search could not find.
    ///
    /// Off by default so the command is usable in a script. With it, anything
    /// still missing is asked for by name, once, and what you type is used for
    /// the rest of the run.
    #[arg(long)]
    pub interactive: bool,
}

pub fn run(args: H5Args, modes: Modes) -> Result<ExitCode> {
    let mut store = open(&args.file, &modes)?;
    store.answers_itself();

    let mut pointers = pointers_of(&store);
    let rows = repair::survey_of(&store, &pointers);
    if rows.is_empty() {
        println!("no external array in this package");
        return Ok(ExitCode::SUCCESS);
    }
    for line in lines(&rows) {
        println!("{line}");
    }

    // Anything still missing, asked for by name - once, and reused for the
    // rest of the run.
    let mut missing = rows.values().any(|row| row.missing > 0);
    if args.interactive && missing {
        ask(&mut store, &rows);
        // Ask again, now that the caller has said where things are.
        pointers = pointers_of(&store);
        missing = repair::survey_of(&store, &pointers)
            .values()
            .any(|row| row.missing > 0);
    }
    let found = match missing {
        false => ExitCode::SUCCESS,
        true => ExitCode::from(1),
    };

    let Some(out) = args.fix else {
        return Ok(found);
    };

    let options = PlanOptions {
        outside: args.outside,
    };
    let plan = repair::plan_of(&store, &pointers, &options);
    for line in left_lines(&plan) {
        eprintln!("{line}");
    }
    let Some(fixed) = repair::write(&mut store, &plan, &out)? else {
        println!("{}", nothing_written(&plan));
        return Ok(found);
    };
    for (declared, name) in &fixed.renamed {
        println!("`{declared}` → `{name}`");
    }
    for diagnostic in &fixed.diagnostics {
        eprintln!("  [{:?}] {}", diagnostic.severity, diagnostic.message);
    }
    println!(
        "{} declaration(s) rewritten → {}",
        fixed.declarations,
        out.display()
    );
    let written = open(&out, &modes)?;
    let lost = fixed.lost(&written);
    if lost > 0 {
        eprintln!(
            "warning: {} array pointer(s) named a file before and name none now (was {}). \
             The package used an `externalResource` relationship the writer does not reproduce; \
             `{}` still reads, because the search finds the file, but another tool may not.",
            lost,
            fixed.before,
            out.display()
        );
        return Ok(ExitCode::from(1));
    }
    Ok(found)
}

/// Every pointer of the package: no progress shown, nothing to cancel.
fn pointers_of(store: &EpcStore) -> ArrayPointers {
    store
        .array_pointers(&mut |_, _| {}, &|| false)
        .unwrap_or_default()
}

/// Ask for a path for each name some arrays of which are nowhere.
fn ask(store: &mut EpcStore, rows: &BTreeMap<String, Row>) {
    use std::io::Write;
    for (declared, _) in rows.iter().filter(|(_, row)| row.missing > 0) {
        print!("path for `{}` (blank to skip): ", shown(declared));
        std::io::stdout().flush().ok();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_err() {
            break;
        }
        let path = line.trim();
        if path.is_empty() {
            continue;
        }
        store.external_files_mut().set(declared.clone(), path);
    }
}

fn shown(declared: &str) -> &str {
    match declared.is_empty() {
        true => "(unnamed)",
        false => declared,
    }
}

/// What the survey says: one line per file found for a name, one for the arrays that
/// are nowhere, then what makes the answer uncertain.
fn lines(rows: &BTreeMap<String, Row>) -> Vec<String> {
    let mut out = Vec::new();
    for (declared, row) in rows {
        let name = shown(declared);
        for file in &row.files {
            let why = match file.resolution.agrees() {
                true => String::new(),
                false => format!("  [{}]", file.resolution.origin.describe()),
            };
            out.push(format!(
                "{name}  {} pointer(s)  → {}{why}",
                file.pointers,
                file.resolution.path.display()
            ));
        }
        if row.missing > 0 {
            out.push(format!(
                "{name}  {} pointer(s)  → NOT FOUND  (looking for `{}`)",
                row.missing_pointers, row.example
            ));
        }
        out.extend(row.unopened.iter().map(unopened_line));
        out.extend(row.also_in.iter().map(|rival| {
            format!(
                "  {} of these dataset(s) are also in {}",
                rival.datasets,
                rival.path.display()
            )
        }));
    }
    out
}

fn unopened_line(file: &UnopenedFile) -> String {
    format!("  could not be opened: {} ({})", file.path.display(), file.reason)
}

/// What a fix leaves as it is, for stderr.
fn left_lines(plan: &Repair) -> Vec<String> {
    let mut out: Vec<String> = plan
        .left
        .iter()
        .map(|left| {
            let remedy = match left.why {
                repair::LeftWhy::Outside => "; copy it beside the package, or pass `--outside`",
                _ => "; copy it beside the package",
            };
            format!(
                "warning: `{}` is left as it is, {} pointer(s) read from {}: {}{remedy}",
                shown(&left.declared),
                left.pointers,
                left.path.display(),
                left.why
            )
        })
        .collect();
    out.extend(plan.missing.iter().map(|missing| {
        format!(
            "warning: {} pointer(s) of `{}` are in no file, and go on naming it",
            missing.pointers,
            shown(&missing.declared)
        )
    }));
    if !plan.unread.is_empty() {
        out.push(format!(
            "warning: {} object(s) could not be read, and are not corrected",
            plan.unread.len()
        ));
    }
    out
}

/// Why no package was written: everything is right, or nothing could be corrected.
fn nothing_written(plan: &Repair) -> &'static str {
    match plan.is_right() {
        true => "nothing to fix: every array names the file it is in",
        false => "nothing was written: no name could be corrected",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use energyml_storage::repair::{FoundFile, LeftName, LeftWhy, MissingName, RivalFile};
    use energyml_storage::{Origin, Resolution};

    fn found(path: &str, origin: Origin, pointers: usize) -> FoundFile {
        FoundFile {
            resolution: Resolution {
                declared: "model.h5".to_string(),
                path: path.into(),
                origin,
            },
            datasets: pointers,
            pointers,
        }
    }

    #[test]
    fn each_file_the_missing_arrays_and_the_doubts_have_a_line() {
        let row = Row {
            files: vec![
                found("model.h5", Origin::Declared, 4),
                found("other.h5", Origin::Neighbour, 2),
            ],
            missing: 3,
            missing_pointers: 5,
            example: "/lost".to_string(),
            unopened: vec![UnopenedFile {
                path: "bad.h5".into(),
                reason: "not a file of this format".to_string(),
            }],
            also_in: vec![RivalFile {
                path: "copy.h5".into(),
                datasets: 2,
            }],
            ..Default::default()
        };
        assert_eq!(
            lines(&BTreeMap::from([("model.h5".to_string(), row)])),
            [
                "model.h5  4 pointer(s)  → model.h5",
                "model.h5  2 pointer(s)  → other.h5  [another file in the package's folder]",
                "model.h5  5 pointer(s)  → NOT FOUND  (looking for `/lost`)",
                "  could not be opened: bad.h5 (not a file of this format)",
                "  2 of these dataset(s) are also in copy.h5",
            ]
        );
        // Break it: print the first file of a row only.
    }

    #[test]
    fn a_file_that_is_not_found_is_not_nothing_to_fix() {
        let mut plan = Repair::default();
        assert!(nothing_written(&plan).starts_with("nothing to fix"));
        plan.missing.push(MissingName {
            declared: "model.h5".to_string(),
            datasets: 3,
            pointers: 5,
            unopened: Vec::new(),
        });
        assert!(nothing_written(&plan).starts_with("nothing was written"));
        let said = left_lines(&plan);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("5 pointer(s) of `model.h5` are in no file"),
            "{said:?}"
        );
        // Break it: answer "nothing to fix" whenever nothing is rewritten.
    }

    #[test]
    fn a_name_left_says_why_and_what_to_do() {
        let mut plan = Repair::default();
        for why in [LeftWhy::Outside, LeftWhy::OtherMachine] {
            plan.left.push(LeftName {
                declared: "model.h5".to_string(),
                path: "elsewhere/x.h5".into(),
                why,
                datasets: 1,
                pointers: 1,
            });
        }
        let said = left_lines(&plan);
        assert!(said[0].contains("--outside"), "{said:?}");
        assert!(
            !said[1].contains("--outside") && said[1].contains("another machine"),
            "the option would change nothing there: {said:?}"
        );
        // Break it: offer `--outside` for a file on another machine.
    }
}

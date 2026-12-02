# Contributing to energyml-rust

Thank you for helping. Bug reports, reproductions and pull requests are welcome. By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md). Security problems go through [SECURITY.md](SECURITY.md), never through a public issue.

Everything - code, comments, messages, documentation - is written in **English**.

## The rules that matter

1. **`crates/generated/` is never edited by hand.** It is written by an internal Geosiris generator from the Energistics schemas, and a CI check rejects any change to it that does not come from the regeneration bot. If you find a defect in generated code, **open an issue** describing it; do not send a pull request for it.
2. **Never run `cargo fmt --all`.** rustfmt would rewrite the generated crates. Format with
   `bash scripts/fmt.sh`, which runs rustfmt on every hand-written crate by name; `bash scripts/fmt.sh --check`
   is what CI runs. The hand-written crates are rustfmt-clean: format before you push.
3. **One test binary per crate.** Tests live in `tests/main.rs` with one `mod` line per test file; a new test file that is not declared there does not run. A test that must own process state keeps its own `[[test]]`.
4. **A test must be able to fail.** Before you push a new check, ask what you would have to break to make it fail; if the answer is "nothing", break something on purpose to find out. A check that passes on an empty set proves nothing.
5. **Refuse by name rather than guess.** Where the specification is ambiguous the library returns a named refusal, not a plausible answer. A missing capability (for example HDF5 not compiled in) is an error that names the missing feature, never an empty result.
6. **Tests are grounded in the specification, not in whatever a real file happens to contain.** Cite the document, page and paragraph in a comment; do not make a test open a reference document at run time.
7. **One door per access.** Look an object up through the existing lookup, build identities through the existing identity type, decide colours through the colour module. A second private implementation is a defect.
8. **Faces hold no logic.** The CLI parses arguments and prints; the Python bridge converts. Anything that decides lives in a library crate first, and is bridged afterwards.
9. **`energyml-core` stays free of native dependencies.** WebAssembly is a hard requirement; HDF5 and similar live behind optional features in the storage layer.
10. **A message and the test that asserts it change in the same commit.** Rewording an error, a refusal or a diagnostic without the assertion that checks it leaves the suite red, or worse, silently stops checking the wording.
11. **Everything here is in English** - code, comments, messages, test names and docs. French appears only as data: values quoted from a file or a French standard, place and geological names.

## Building and testing

```sh
cargo test --workspace -j 4 -- --test-threads=4     # the full suite
cargo test --workspace some_test_name               # one test, across the workspace
cargo test --workspace --test tests crossaudit::    # one module of a crate's test binary
cargo clippy --workspace --all-targets -- -D warnings
```

Do not run `cargo test -p <crate>`: resolving features for one crate differs from the workspace and forces a full rebuild.

Some tests read reference packages written by other tools. They are not in the repository; fetch them (pinned, SHA-256 verified) with:

```sh
python scripts/fetch-fixtures.py        # into target/fixtures/
```

The HDF5 tests need the HDF5 library installed (for example `libhdf5-dev` on Debian/Ubuntu) and the `hdf5` feature.

## Commit messages

Commits follow [Conventional Commits 1.0](https://www.conventionalcommits.org/en/v1.0.0/), the
convention release-plz reads to choose the next version and write the CHANGELOG:

```
<type>(<scope>): <summary in the imperative, lower case, no final full stop>

<why, wrapped at 100 columns>

BREAKING CHANGE: <what a caller must change>   (only for a breaking change)
```

- **type**: `feat` (a new capability), `fix` (a bug fix), `perf`, `refactor`, `docs`, `test`,
  `build`, `ci`, `chore`, `revert`.
- **scope**: the crate without its `energyml-` prefix (`storage`, `build`, `cli`, `schemas`), or
  a broader word when several crates move together (`deps`, `ci`).
- **breaking change**: a `!` after the scope (`feat(storage)!: ...`) and a `BREAKING CHANGE:` line
  in the body. `cargo-semver-checks` also runs in CI and flags an API break the message did not
  announce.

Every crate has its own version, and it moves only when the crate changes (see
[Releasing](docs/releasing.md)). The commits that touched a crate choose its next version: before
1.0 a breaking change raises the minor and a `feat` or a `fix` raises the patch; from 1.0 a breaking
change raises the major, a `feat` the minor and a `fix` the patch.

## Stable crates

`energyml-core`, `energyml-derive`, `energyml-log`, the generated crates (`crates/generated/`),
`energyml-storage` and `energyml-schemas` are the layer other projects compile against, and two
incompatible versions of `energyml-core` in one dependency graph give two sets of distinct types
and trait errors that point at nothing. A change to one of them is held to a stricter rule.

**What counts as a breaking change** goes beyond what `cargo-semver-checks` reports. In these crates
it is also:

- a change to the **serialised form**: the XML or JSON that is read or written, a renamed or
  removed field, a different element order or default, whether or not the Rust types changed;
- a **feature** removed or renamed, or a change to the default features;
- a rise of the **MSRV** (`rust-version`);
- a change to the **code that `energyml-derive` emits**, since it is compiled into every crate
  that uses it;
- a variant added to a public enumeration that is not `#[non_exhaustive]`, and a public
  dependency whose type is exposed moving to a new major (`zip`, `hdf5`, `pyo3`).

**A minor version** of `energyml-core` or `energyml-derive` is taken only on an explicit decision,
written in the pull request and reviewed by a second maintainer: it republishes about thirty
crates (see [what a breaking change republishes](docs/releasing.md#what-a-breaking-change-republishes))
and forces every downstream project to move at once. Prefer deprecating for one release, keeping
the old name working, before removing it. A pull request that breaks lists in its description
the crates it forces to be republished (`bash scripts/prerelease.sh --dry-run` prints them) and
the crates that re-export what it changed.

**A break is marked in the `CHANGELOG.md`** of the crate: release-plz writes the entry of a
breaking commit (`feat!`, or a `BREAKING CHANGE:` footer) with `[**breaking**]`. Write that
commit's summary and footer as the instruction to a caller: what to rename, replace or stop
doing.

## Pull requests

- Keep a pull request to one subject, with a description of what changes and why.
- Add or update tests and documentation with the code.
- CI must pass: formatting per crate, clippy with `-D warnings`, tests on Linux, macOS and Windows, wasm32 checks, docs without warnings, `cargo deny`.
- Commit messages follow the convention above.

## Licence

By contributing you agree that your contribution is licensed under the [Apache License 2.0](LICENSE), as the rest of the project.

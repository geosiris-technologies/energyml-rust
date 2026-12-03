# Releasing

How the crates and the Python wheels of this repository are published. Nothing
is published from a workstation once the first release is out: publication runs
from the CI of this repository, on its default branch, with credentials that
only protected workflows can read.

## One version per crate

**Every crate has its own `version`**, written in its own `Cargo.toml`; there is no
version shared by the workspace. `release-plz` chooses the next one of each crate
from the conventional commits that touched it and from `cargo-semver-checks`, and
tags it `<crate>-vX.Y.Z`.

| Question | Answer |
|---|---|
| Which crates does a release publish? | Only the versions that are not on crates.io yet. A crate that did not change keeps its version and is not published again. |
| Where is the list of what a release published? | In the `CHANGELOG.md` of each crate, and in the `<crate>-vX.Y.Z` tags. |
| When does a crate change version? | When its own files changed, or when a crate it depends on moved to a version its requirement no longer accepts (see [the cascade](#what-a-breaking-change-republishes)). |
| Who may take a minor version of `energyml-core`? | Only an explicit, reviewed decision: see [Stable crates](../CONTRIBUTING.md#stable-crates). |

### The product number

The command line, its archives, the Docker image and the Python wheel are one
product, and the product has one number: the version of `energyml-cli`. A GitHub
release is tagged with it, `vX.Y.Z`, and the workflows refuse a tag that differs.
The wheel takes that number when it is built (PEP 440 spelling: `0.5.0a1` for
`0.5.0-alpha.1`); the version in `energyml-python`'s own manifest is not used, and
release-plz does not move it. A release that brings features moves the product's
minor version even in 0.x (`features_always_increment_minor` on `energyml-cli`
only): a library keeps Cargo's 0.x rules, the product says what changed. The
`energyml` facade crate is a library like the others, with its own version.

A library crate can be released alone, without the product: its tag is
`<crate>-vX.Y.Z`, and it builds no wheel, no archive and no image (their workflows
listen to `v*`, `python-v*` and `energyml-cli-v*`). That is how a fix in the stable
layer goes out without a new command line.

### The version written in the files

Two places write a version into the files the tools produce, and each writes the
version of **the crate that writes**, not the product number:

| Where | Written | Version |
|---|---|---|
| `energyml-core`, `CITATION_FORMAT` | `Geosiris:energyml-rust:<version>` in the citation format of produced objects | `energyml-core` |
| `energyml-storage`, the creator of an EPC package | `Geosiris:energyml-rust:<version>` in the package properties | `energyml-storage` |

So a file written by the 0.5 command line may say `0.4.2` if the library that wrote
it is still at `0.4.2`. That is intended: the value names the code that produced the
bytes, and a library that did not change did not change its output.

## Making a release

Two branches: `dev`, where changes are integrated, and `main`, which holds what
was released. **Nothing is published by a push**: a published GitHub release
publishes everything at once, and it is created by a maintainer.

```mermaid
flowchart LR
    dev[dev] -->|pull request| main[main]
    main --> rp[release pull request<br/>from release-plz]
    rp -->|merge| ready[versions and CHANGELOGs on main]
    ready -->|GitHub release vX.Y.Z| pub[crates.io, PyPI, archives, image]
    dev -.->|scripts/prerelease.sh| pre[pre-release on dev]
    pre -.->|GitHub release vX.Y.Z-alpha.N| pub
```

**A release** (`vX.Y.Z`), from `main`:

1. **Merge `dev` into `main`** (a pull request `dev` to `main`).
2. **Merge the release pull request.** `release-plz` keeps one open on `main`,
   opened by the release bot app: the version bumps, the requirements between
   crates and every `CHANGELOG.md`, written from the conventional commits.
   Merging it publishes nothing. When some crates still carry a pre-release
   version (`0.5.0-alpha.2`), `release-plz` does not move them to the final
   version on its own: run `bash scripts/prerelease.sh --final` on `dev` first and
   merge that commit (one commit `chore: X.Y.Z`). It may meanwhile propose the
   next pre-release: close that pull request without merging it when the final
   version is coming.
3. **Create a GitHub release** (Releases > Draft a new release): a new tag
   `vX.Y.Z` on `main`, where `X.Y.Z` is the version of `energyml-cli`; title
   `vX.Y.Z`; notes ("Generate release notes" gives a start). Publish it.
4. **Update `CITATION.cff`**: `version` and `date-released` take the product
   version and the release date (one line each, in the release pull request or
   right after it).

**A release of one library** (`<crate>-vX.Y.Z`), from `main`: the same pull
request, then a GitHub release whose tag is `<crate>-vX.Y.Z`. Only crates.io is
published; `CITATION.cff` does not change.

### A pre-release

A pre-release (`vX.Y.Z-alpha.N`, `-beta.N`, `-rc.N`) is cut from `dev` with
`scripts/prerelease.sh`. It needs git, bash 4 and awk, reads no network and
publishes nothing.

```sh
bash scripts/prerelease.sh --dry-run          # the table, nothing written
bash scripts/prerelease.sh                    # writes manifests and Cargo.lock
bash scripts/prerelease.sh --channel rc       # alpha (default), beta or rc
bash scripts/prerelease.sh --bump energyml-core=minor --force energyml-sheet
bash scripts/prerelease.sh --final            # drop the suffix before the release
```

What it does:

1. Finds the last tag of each crate (`<crate>-vX.Y.Z`, pre-releases included; git is
   told how to rank `0.5.0-alpha.1` before `0.5.0` with `versionsort.suffix`). A crate
   without a tag is `new` and kept as it is.
2. A crate is **changed** when its files differ from that tag. The `CHANGELOG.md`, the
   crate's own `version` line and the `version` written on a line that requires another
   crate of the repository do not count.
3. Reads the commits since the last stable tag to choose the level: a `!` or a
   `BREAKING CHANGE` is a minor before 1.0 and a major after; `feat` is a patch before
   1.0 and a minor after; anything else is a patch. `--bump` overrides the level.
4. Gives a changed crate `<next version>-<channel>.N` (N goes up when the crate already
   is a pre-release of that version).
5. Raises the crates that depend on a moved crate, at patch level, and so on up the
   graph: a requirement on a pre-release is exact (`=X.Y.Z-alpha.N`), so their manifest
   changes whatever their code does. The product crates are given the highest of their
   three versions.
6. Rewrites the `version` of every requirement on a moved crate, in every manifest and
   in `[workspace.dependencies]`, checks that each requirement accepts the version it
   points at, then runs `cargo update --workspace --offline` (`--no-lock` skips it).
   Nothing is left half written: files are prepared aside, checked and copied last.

It prints one row per crate it moves (`crate | last tag | from | to | reason`) and the
product tag. **Review the diff**, commit it (`chore: prerelease X.Y.Z-alpha.N`), push it
to `dev`, then create the GitHub release on `dev` with the tag `vX.Y.Z-alpha.N` and tick
**"Set as a pre-release"**. A release from `dev` that is not marked as a pre-release is
refused.

The script does not read what a crate re-exports: a crate that re-exports a type of a
dependency whose API broke has broken its own API too. Raise it by hand with `--bump`
before the release, and let `cargo-semver-checks` confirm it on the final version.

The test of the script, `bash scripts/prerelease.test.sh`, builds a throw-away git
repository of fake crates, so it runs anywhere and publishes nothing; the CI runs it.

Cargo never picks a pre-release unless it is asked for by name
(`energyml = "=0.5.0-alpha.1"`), and pip only with `--pre`.

### What a release starts

Publishing a release or a pre-release starts, each from the release:

| What | Where | Workflow |
|---|---|---|
| the library crates whose version is not yet published (see the order below) | crates.io | `release-plz.yml`, which also tags each crate `<crate>-vX.Y.Z` |
| `energyml-rust` wheels and sdist (imported as `energyml.rust`) | PyPI | `python.yml` |
| the `energyml` archives, one per target, with `SHA256SUMS` | attached to this release | `release-cli.yml` |
| the `energyml` image: `X.Y.Z`, `X.Y` and `latest` for a release; `X.Y.Z-pre` and `dev` for a pre-release | `ghcr.io/geosiris-technologies/energyml` | `docker.yml`, once `IMAGE_PUBLISH` is `true` |
| not published | | `energyml-tests`, `energyml-roundtrip`, `energyml-python` as a crate (it ships as wheels) |

Each workflow first checks that the tag names the version of the crate it builds
(`energyml-cli` for the archives, the image and the wheels), and stops before
uploading anything otherwise.

Between releases, every push to `main` that touches the crates publishes a
development build of the wheels to TestPyPI (`X.Y.(Z+1).devN`), and the image
`edge`. Neither is a release. A push to `dev` builds the same wheels without
publishing them: a build is about 350 MB, and TestPyPI caps a project at 10 GB.
When it is full anyway, the old development versions are deleted by hand (the
web interface, or a tool such as `pypi-cleanup` with the maintainer's login):
an API token cannot delete.

Dependency updates (Dependabot) target `dev`, like any other change.

## What a breaking change republishes

A requirement between two crates is `^X.Y.Z`: before 1.0, a new minor is a break. When
`energyml-core` takes a new minor, every crate that requires it must change its
requirement, so it must be published again, and so on up the graph. A crate that has
nothing else to say gets a patch version whose only change is the requirement.

| Layer (see the order below) | Crates | Republished by a minor of `energyml-core` |
|---|---|---|
| 1 | `energyml-derive`, `energyml-build-derive`, `energyml-log`, `energyml-geostat` | no |
| 2 | `energyml-core` | the new minor itself |
| 3 | the four `energyml-eml-*` | yes |
| 4 | the eight RESQML, WITSML and PRODML crates | yes |
| 5 to 7 | `energyml-schemas`, `energyml-storage`, `energyml-domain` | yes |
| 8 to 12 | `energyml-geometry`, `-proj`, `-sheet`, `-rules`, `-analysis`, `-cache`, `-export`, `-section`, `-build`, `-providers`, and the crates the table below does not list (`energyml-views`, `energyml-mcp`) | yes |
| 13 | `energyml-cli` and `energyml` (and the wheel, built from the product) | yes, and the product number moves |

That is about thirty republications for one decision, plus a new version of every
downstream repository that names those crates (the ETP stack in `retp`). The exact
list of a given change is what `bash scripts/prerelease.sh --dry-run` prints. This is
why the stable layer takes a minor only on an explicit, reviewed decision, and why
the cheapest fix of a break is a deprecation one minor earlier: see
[Stable crates](../CONTRIBUTING.md#stable-crates).

A patch of `energyml-core` republishes nothing else: `^0.4.0` accepts `0.4.1`.

## Publication order

A crate can be published only when everything it depends on is already on
crates.io. The order below comes from the manifests: normal and build
dependencies decide it. Dev-dependencies on a crate of this repository carry no
`version`: `cargo publish` drops them from the published manifest, so they do not
constrain the order (a dev-dependency with a `version` is resolved against the
registry, and on 14/10/2026 that stopped a release at `energyml-storage`, whose
tests use the generated crates `release-plz` had not published yet). Crates of
one level do not depend on each other and can go in any order.

| Level | Crates |
|---|---|
| 1 | `energyml-derive`, `energyml-build-derive`, `energyml-log`, `energyml-geostat` |
| 2 | `energyml-core` |
| 3 | `energyml-eml-2-0`, `energyml-eml-2-1`, `energyml-eml-2-2`, `energyml-eml-2-3` |
| 4 | `energyml-resqml-2-0-1`, `energyml-resqml-2-2`, `energyml-resqml-2-2-dev3`, `energyml-witsml-2-0`, `energyml-witsml-2-1`, `energyml-prodml-2-0`, `energyml-prodml-2-2`, `energyml-prodml-2-3` |
| 5 | `energyml-schemas` |
| 6 | `energyml-storage` |
| 7 | `energyml-domain` |
| 8 | `energyml-geometry`, `energyml-proj`, `energyml-sheet`, `energyml-rules` |
| 9 | `energyml-analysis`, `energyml-cache`, `energyml-export` |
| 10 | `energyml-section` |
| 11 | `energyml-build` |
| 12 | `energyml-providers` |
| 13 | `energyml-cli`, `energyml` |

Why `energyml-schemas` is so early: `energyml-storage` and the others use it in
their tests. Looking at normal dependencies alone, `energyml-schemas` would come
after `energyml-storage`, and `energyml-storage` could not be packaged.

Everything that depends on the generated crates must wait for **all** of them
(`energyml-schemas` lists every release). The ETP stack lives in the
[`retp`](https://github.com/geosiris-technologies/retp) repository and depends
on `energyml-core`, `energyml-storage` and `energyml-schemas`: publish those
three first, then follow `retp`'s own order. Because a crate that did not change
keeps its version, `retp` needs a change only when a crate it names takes a version
its requirement refuses.

`release-plz` computes this order itself once the crates are on the registry.
The order matters for the **first** publication of each crate, which is done
once, in order, by a maintainer with a short-lived API token; trusted publishing
is then configured per crate on crates.io (owner `geosiris-technologies`,
repository `energyml-rust`, workflow `release-plz.yml`, environment `crates-io`)
and every later release goes through the workflow. Until its first publication,
a new crate is marked `publish = false` in `release-plz.toml`, so that the
workflow leaves it alone; the mark is removed once trusted publishing is
configured. The `crates-io` environment only accepts deployments from `main`
and `dev`.

## The publication switch

The repository variable `RELEASE_PLZ_PUBLISH` is the switch for crates.io:
`release` publishes on a published GitHub release; unset (or any other value),
nothing is published, which is how a new repository starts. A release's tag must
be `vX.Y.Z` with `X.Y.Z` the version of `energyml-cli`, or `<crate>-vX.Y.Z` with
that version in the manifest of the crate, and its commit must be on `main` (or on
`dev` for a pre-release). `PYPI_PUBLISH`, `TESTPYPI_PUBLISH` and `IMAGE_PUBLISH` are
the switches of the wheels and of the image.

## The dev-dependency cycle between `energyml-rules` and `energyml-domain`

`energyml-rules` uses `energyml-domain` in its tests (it crosses the rules of
the registry with `energyml_domain::integrity::checks()`). Today
`energyml-domain` does **not** depend on `energyml-rules`, so there is no cycle
at all, and the order above puts `energyml-rules` after `energyml-domain`.

The risk is the day `energyml-domain` starts to depend on `energyml-rules`:
crates.io refuses a dependency cycle only between normal dependencies, but a
dev-dependency **with a `version`** is kept in the published manifest and must
be found on the registry when the crate is packaged, so neither crate could be
published first. The dev-dependency of `energyml-rules` therefore has **no
`version`** (`energyml-domain = { path = "../energyml-domain" }`): `cargo
publish` removes such a dev-dependency from the published manifest, and the two
crates are independent at publication whatever their order. Do not add a
`version` to it. The same remedy applies to any dev-dependency that would close
a loop.

## Python wheels

The metadata of the wheels is in
[`crates/energyml-python/pyproject.toml`](../crates/energyml-python/pyproject.toml)
(distribution `energyml-rust`; the version is read from the crate). A GitHub
release `vX.Y.Z` builds the wheels for eight targets and the sdist, with HDF5
compiled in, and uploads them by PyPI trusted publishing (environment `pypi`).
The tag `python-vX.Y.Z` does the same for the Python package alone. Either tag
must equal the version of the crate; the `version` job fails otherwise.
A pre-release `X.Y.Z-alpha.N` is spelled `X.Y.ZaN` on PyPI (PEP 440).
Development builds go to TestPyPI (environment `testpypi`) from every push to
`main` or `dev`.

## The documentation build

docs.rs builds each crate on Linux with the features of its
`[package.metadata.docs.rs]`, with `--cfg docsrs` and a nightly compiler. The
`docsrs` job of the CI does the same, so a crate that would not build there is
found before the release, not after.

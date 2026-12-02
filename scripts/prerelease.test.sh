#!/usr/bin/env bash
# Tests scripts/prerelease.sh. Run: bash scripts/prerelease.test.sh
#
# Each case runs the script in a throw-away git repository of fake crates, built in a
# temporary folder: no network, no publication, nothing of this repository is touched.
# The fake workspace (every crate starts at 0.4.0, tagged `<crate>-v0.4.0`):
#
#   fk-a <- fk-b <- fk-c        fk-b is required through `{ workspace = true }`
#   fk-d                         alone
#   energyml-cli, energyml-python (on fk-c) and energyml (on fk-a): the product
#
# `cargo metadata --offline` checks the written manifests when cargo is installed.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$here/prerelease.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fail=0
has() { # name text needle
  grep -Fq -- "$3" <<<"$2" || { echo "FAIL $1: missing: $3"; fail=1; }
}
hasnt() {
  if grep -Fq -- "$3" <<<"$2"; then echo "FAIL $1: unexpected: $3"; fail=1; fi
}
file_has() { # name file needle
  grep -Fq -- "$3" "$2" || { echo "FAIL $1: $2 lacks: $3"; fail=1; }
}
clean() { # name dir
  if [ -n "$(git -C "$2" status --porcelain)" ]; then echo "FAIL $1: the tree is not clean"; fail=1; fi
}
metadata_ok() { # name dir
  command -v cargo >/dev/null 2>&1 || return 0
  (cd "$2" && cargo metadata --offline --format-version 1 >/dev/null 2>&1) ||
    { echo "FAIL $1: cargo metadata refuses the manifests"; fail=1; }
}
run() { # dir args...
  local dir=$1
  shift
  (cd "$dir" && bash "$SCRIPT" "$@")
}

crate() { # name [dependency line]
  mkdir -p "crates/$1/src"
  : >"crates/$1/src/lib.rs"
  {
    printf '[package]\nname = "%s"\nversion = "0.4.0"\nedition = "2021"\n\n[dependencies]\n' "$1"
    if [ -n "${2:-}" ]; then printf '%s\n' "$2"; fi
  } >"crates/$1/Cargo.toml"
}

fixture() { # dir
  mkdir -p "$1"
  (
    cd "$1"
    git init -q
    git config user.email "test@example.invalid"
    git config user.name "test"
    git config commit.gpgsign false
    git config tag.gpgsign false
    crate fk-a
    crate fk-b 'fk-a = { path = "../fk-a", version = "0.4.0" }'
    crate fk-c 'fk-b = { workspace = true }'
    crate fk-d
    crate energyml-cli 'fk-c = { path = "../fk-c", version = "0.4.0" }'
    crate energyml-python 'fk-c = { path = "../fk-c", version = "0.4.0" }'
    crate energyml 'fk-a = { path = "../fk-a", version = "0.4.0" }'
    printf '[workspace]\nmembers = ["crates/*"]\nresolver = "2"\n\n[workspace.dependencies]\nfk-b = { path = "crates/fk-b", version = "0.4.0" }\n' >Cargo.toml
    git add -A
    git commit -q -m "chore: start"
    for c in fk-a fk-b fk-c fk-d energyml-cli energyml-python energyml; do git tag "$c-v0.4.0"; done
    git tag v0.4.0
  )
}

commit_in() { # dir crate message [body]
  (
    cd "$1"
    echo "// change" >>"crates/$2/src/lib.rs"
    git add -A
    if [ -n "${4:-}" ]; then git commit -q -m "$3" -m "$4"; else git commit -q -m "$3"; fi
  )
}

# 1. Nothing changed: nothing to do, nothing written.
fx1=$work/one
fixture "$fx1"
out=$(run "$fx1")
has "unchanged" "$out" "no crate changed since its last tag"
clean "unchanged" "$fx1"

# 2. A fix in fk-a: it, its dependents and the product move; fk-d does not.
commit_in "$fx1" fk-a "fix(fk-a): correct a thing"
out=$(run "$fx1" --dry-run)
has "fix" "$out" "fk-a | fk-a-v0.4.0 | 0.4.0 | 0.4.1-alpha.1 | changed (patch)"
has "fix" "$out" "fk-b | fk-b-v0.4.0 | 0.4.0 | 0.4.1-alpha.1 | forced by fk-a"
has "fix" "$out" "fk-c | fk-c-v0.4.0 | 0.4.0 | 0.4.1-alpha.1 | forced by fk-b"
has "fix" "$out" "energyml-cli | energyml-cli-v0.4.0 | 0.4.0 | 0.4.1-alpha.1 | forced by fk-c"
has "fix" "$out" "energyml | energyml-v0.4.0 | 0.4.0 | 0.4.1-alpha.1 | forced by fk-a"
has "fix" "$out" "product tag: v0.4.1-alpha.1"
hasnt "fix" "$out" "fk-d |"
# 3. --dry-run writes nothing.
has "dry run" "$out" "dry run: nothing written"
clean "dry run" "$fx1"

# 4. The real run aligns the versions and every requirement on them, the workspace table
#    and a `{ workspace = true }` requirement included.
run "$fx1" --no-lock >/dev/null
file_has "write" "$fx1/crates/fk-a/Cargo.toml" 'version = "0.4.1-alpha.1"'
file_has "write" "$fx1/crates/fk-b/Cargo.toml" 'fk-a = { path = "../fk-a", version = "=0.4.1-alpha.1" }'
file_has "write" "$fx1/crates/energyml-cli/Cargo.toml" 'fk-c = { path = "../fk-c", version = "=0.4.1-alpha.1" }'
file_has "write" "$fx1/Cargo.toml" 'fk-b = { path = "crates/fk-b", version = "=0.4.1-alpha.1" }'
file_has "write" "$fx1/crates/fk-d/Cargo.toml" 'version = "0.4.0"'
for c in energyml-cli energyml-python energyml; do
  file_has "product" "$fx1/crates/$c/Cargo.toml" 'version = "0.4.1-alpha.1"'
done
if ! git -C "$fx1" diff --quiet -- crates/fk-d; then echo "FAIL write: fk-d was touched"; fail=1; fi
metadata_ok "write" "$fx1"

# 5. Second pass over the commit of the first: a version line or a requirement is not a
#    change (fk-b is `forced`, not `changed`), and the pre-release number goes up.
git -C "$fx1" add -A
git -C "$fx1" commit -q -m "chore: prerelease 0.4.1-alpha.1"
out=$(run "$fx1" --dry-run)
has "second pass" "$out" "fk-a | fk-a-v0.4.0 | 0.4.1-alpha.1 | 0.4.1-alpha.2 | changed (patch)"
has "second pass" "$out" "fk-b | fk-b-v0.4.0 | 0.4.1-alpha.1 | 0.4.1-alpha.2 | forced by fk-a"
hasnt "second pass" "$out" "fk-d |"

# 6. A breaking change before 1.0 is a minor; a dependent on it takes the exact version.
fx2=$work/two
fixture "$fx2"
commit_in "$fx2" fk-a "feat(fk-a)!: rename a thing" "BREAKING CHANGE: callers must use the new name"
out=$(run "$fx2" --dry-run)
has "breaking" "$out" "fk-a | fk-a-v0.4.0 | 0.4.0 | 0.5.0-alpha.1 | changed (minor)"
has "breaking" "$out" "fk-b | fk-b-v0.4.0 | 0.4.0 | 0.4.1-alpha.1 | forced by fk-a"
hasnt "breaking" "$out" "fk-d |"

# 7. `--bump` on a product crate raises the three to one number.
out=$(run "$fx2" --dry-run --bump energyml-cli=minor)
has "product" "$out" "energyml-cli | energyml-cli-v0.4.0 | 0.4.0 | 0.5.0-alpha.1 | --bump (minor)"
has "product" "$out" "energyml-python | energyml-python-v0.4.0 | 0.4.0 | 0.5.0-alpha.1 | product"
has "product" "$out" "product tag: v0.5.0-alpha.1"

# 8. --final drops every suffix and writes plain requirements again.
run "$fx2" --no-lock >/dev/null
file_has "breaking" "$fx2/crates/fk-b/Cargo.toml" 'fk-a = { path = "../fk-a", version = "=0.5.0-alpha.1" }'
metadata_ok "breaking" "$fx2"
git -C "$fx2" add -A
git -C "$fx2" commit -q -m "chore: prerelease 0.4.1-alpha.1"
run "$fx2" --final --no-lock >/dev/null
file_has "final" "$fx2/crates/fk-a/Cargo.toml" 'version = "0.5.0"'
file_has "final" "$fx2/crates/fk-b/Cargo.toml" 'fk-a = { path = "../fk-a", version = "0.5.0" }'
file_has "final" "$fx2/crates/fk-b/Cargo.toml" 'version = "0.4.1"'
if grep -rq -- '-alpha' "$fx2/crates" "$fx2/Cargo.toml"; then echo "FAIL final: a pre-release suffix is left"; fail=1; fi
metadata_ok "final" "$fx2"

# 9. Tags: git sorts `0.5.0-alpha.1` after `0.5.0` unless told otherwise, and `alpha.10`
#    must come after `alpha.2`.
fx3=$work/three
fixture "$fx3"
git -C "$fx3" tag fk-d-v0.5.0-alpha.1
git -C "$fx3" tag fk-d-v0.5.0
git -C "$fx3" tag fk-d-v0.4.9
git -C "$fx3" tag fk-a-v0.6.0-alpha.2
git -C "$fx3" tag fk-a-v0.6.0-alpha.10
got=$(cd "$fx3" && source "$SCRIPT" && last_tag fk-d)
[ "$got" = "fk-d-v0.5.0" ] || { echo "FAIL tags: last tag of fk-d is '$got', wanted fk-d-v0.5.0"; fail=1; }
got=$(cd "$fx3" && source "$SCRIPT" && last_tag fk-a)
[ "$got" = "fk-a-v0.6.0-alpha.10" ] || { echo "FAIL tags: last tag of fk-a is '$got', wanted fk-a-v0.6.0-alpha.10"; fail=1; }
got=$(cd "$fx3" && source "$SCRIPT" && last_stable_tag fk-a)
[ "$got" = "fk-a-v0.4.0" ] || { echo "FAIL tags: last stable tag of fk-a is '$got', wanted fk-a-v0.4.0"; fail=1; }

# 10. An unknown channel is refused before anything is read.
if (cd "$fx3" && bash "$SCRIPT" --channel nightly >/dev/null 2>&1); then
  echo "FAIL channel: nightly was accepted"
  fail=1
fi

[ "$fail" -eq 0 ] && echo "prerelease: all cases pass"
exit "$fail"

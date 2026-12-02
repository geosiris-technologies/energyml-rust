#!/usr/bin/env bash
# Prepare a pre-release: give every crate that changed since its last tag the next
# pre-release version, and align everything that names those versions.
#
#   bash scripts/prerelease.sh [--channel alpha|beta|rc] [--dry-run] [--no-lock]
#                              [--force <crate>]... [--bump <crate>=patch|minor|major]...
#   bash scripts/prerelease.sh --final [--dry-run] [--no-lock]
#
# What it does, per crate (every crate carries its own `version`):
#   1. finds the last tag `<crate>-vX.Y.Z[-pre.N]`; a crate with none is `new` and left alone;
#   2. a crate whose files differ from that tag (CHANGELOG.md, its own version line and the
#      version of the repository crates it requires do not count) is `changed`;
#   3. the level comes from the conventional commits since the last STABLE tag: `!` or a
#      `BREAKING CHANGE` footer is minor before 1.0 (major after), `feat` is patch before 1.0
#      (minor after), anything else patch. `--bump` overrides it;
#   4. the new version is `<next base>-<channel>.N` (N+1 when the crate already is a pre-release
#      of that base);
#   5. every crate that depends on a crate given a pre-release version is raised too, patch
#      level, and so on up the graph: a requirement on a pre-release is exact (`=X.Y.Z-alpha.N`),
#      which a dependent's published manifest cannot satisfy, so its manifest changes;
#   6. `energyml-cli`, `energyml-python` and `energyml` (the product) are given the same version,
#      the highest of the three, as soon as one of them moves;
#   7. every `version = "..."` of a path dependency on a moved crate is rewritten, in every
#      manifest and in `[workspace.dependencies]`, then `Cargo.lock` is refreshed offline.
#
# `--final` removes the `-channel.N` suffix from every crate that carries one and aligns the
# requirements again (nothing is raised: a stable patch satisfies the old requirements).
#
# It prints one row per crate it moves, plus the product tag. It writes only manifests and
# `Cargo.lock`, never commits, never touches the network, never publishes. Nothing is left half
# done: every file is prepared aside, checked, and only then copied over. `--dry-run` prints
# the table and writes nothing. `--no-lock` skips `cargo update` (and `cargo metadata`).
#
# Needs bash 4 (associative arrays), git, awk, sed. Tested by scripts/prerelease.test.sh.
set -euo pipefail
export LC_ALL=C

PRODUCT=(energyml-cli energyml-python energyml)

usage() {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'
}

# ---------------------------------------------------------------- versions

# Sortable key of a version: base padded, then the pre-release rank. A stable version
# ranks above every pre-release of the same base (`9` against `0...`).
vkey() {
  local v=$1 b p maj min pat chan n r pk
  b=${v%%-*}
  p=""
  [[ $v == *-* ]] && p=${v#*-}
  IFS=. read -r maj min pat <<<"$b"
  if [ -z "$p" ]; then
    pk=9
  else
    chan=${p%%.*}
    n=${p#*.}
    [[ $n =~ ^[0-9]+$ ]] || n=0
    case $chan in
      alpha) r=1 ;;
      beta) r=2 ;;
      rc) r=3 ;;
      *) r=0 ;;
    esac
    pk=$(printf '0%d%05d' "$r" "$((10#$n))")
  fi
  printf '%05d%05d%05d%s' "$((10#$maj))" "$((10#${min:-0}))" "$((10#${pat:-0}))" "$pk"
}

ver_gt() { [[ "$(vkey "$1")" > "$(vkey "$2")" ]]; }
ver_ge() { ! ver_gt "$2" "$1"; }
base_of() { printf '%s' "${1%%-*}"; }
pre_of() { if [[ $1 == *-* ]]; then printf '%s' "${1#*-}"; fi; }

bump_base() {
  local a b c
  IFS=. read -r a b c <<<"$1"
  case $2 in
    major) printf '%s.0.0' "$((a + 1))" ;;
    minor) printf '%s.%s.0' "$a" "$((b + 1))" ;;
    patch) printf '%s.%s.%s' "$a" "$b" "$((c + 1))" ;;
  esac
}

# next_version <last stable version or ""> <level> <current version> <channel>
next_version() {
  local stable=$1 level=$2 cur=$3 chan=$4 tgt cb p
  cb=$(base_of "$cur")
  if [ -n "$stable" ]; then
    tgt=$(bump_base "$stable" "$level")
    if ver_gt "$cb" "$tgt"; then tgt=$cb; fi
  else
    tgt=$cb
  fi
  p=$(pre_of "$cur")
  if [ "$cb" = "$tgt" ] && [[ $p == "$chan".* ]]; then
    printf '%s-%s.%s' "$tgt" "$chan" "$((${p#*.} + 1))"
  else
    printf '%s-%s.1' "$tgt" "$chan"
  fi
}

# Is `v` accepted by the requirement `req` as this repository writes them: `=X.Y.Z-pre.N`
# (exact) or `X.Y.Z` (caret; a pre-release only by its exact version).
satisfies() {
  local req=$1 v=$2 ra rb rc va vb vc
  if [[ $req == =* ]]; then
    [ "${req#=}" = "$v" ]
    return
  fi
  req=${req#^}
  if [[ $v == *-* ]]; then
    [ "$req" = "$v" ]
    return
  fi
  IFS=. read -r ra rb rc <<<"${req%%-*}"
  IFS=. read -r va vb vc <<<"$v"
  [ "$ra" = "$va" ] || return 1
  if [ "$ra" = 0 ]; then
    [ "${rb:-0}" = "${vb:-0}" ] || return 1
  fi
  ver_ge "$v" "$req"
}

req_of() { if [[ $1 == *-* ]]; then printf '=%s' "$1"; else printf '%s' "$1"; fi; }

# ---------------------------------------------------------------- git

# Tags of a crate, newest first. `versionsort.suffix` makes git rank `0.5.0-alpha.1` BEFORE
# `0.5.0`; without it the pre-release would come out as the newest.
tags_of() {
  git -c versionsort.suffix=-alpha -c versionsort.suffix=-beta -c versionsort.suffix=-rc \
    tag --list "$1-v[0-9]*" --sort=-v:refname
}
last_tag() { tags_of "$1" | sed -n 1p; }
last_stable_tag() { { tags_of "$1" | grep -E "^$1-v[0-9]+\.[0-9]+\.[0-9]+\$" || true; } | sed -n 1p; }

# Number of changed lines between a tag and HEAD in a crate directory, leaving out what a
# release itself rewrites: the CHANGELOG, the crate's own version, and the version written
# on a line that requires another crate of the repository.
changed_lines() { # tag dir names
  git diff -U0 --no-color "$1" HEAD -- "$2" ":(exclude)$2/CHANGELOG.md" |
    awk -v names=" $3 " '
      /^(\+\+\+|---)/ { next }
      /^[+-]/ {
        line = substr($0, 2)
        if (line ~ /^version[ \t]*=[ \t]*"/) next
        if (match(line, /^[A-Za-z0-9_-]+/)) {
          key = substr(line, RSTART, RLENGTH)
          if (index(names, " " key " ") > 0 && line ~ /version[ \t]*=/) next
        }
        n++
      }
      END { print n + 0 }'
}

# breaking | feat | other, from the commits that touched `dir` since `tag`.
commit_kind() { # tag dir
  local subj body
  subj=$(git log --format=%s "$1..HEAD" -- "$2" || true)
  body=$(git log --format=%b "$1..HEAD" -- "$2" || true)
  if grep -Eq '^[a-z]+(\([^)]*\))?!:' <<<"$subj" || grep -Eq '^BREAKING[ -]CHANGE' <<<"$body"; then
    echo breaking
  elif grep -Eq '^feat(\([^)]*\))?:' <<<"$subj"; then
    echo feat
  else
    echo other
  fi
}

# ---------------------------------------------------------------- manifests

# Raw right-hand side of `key = ...` inside [package].
pkg_raw() {
  awk -v key="$2" '
    /^\[/ { inpkg = ($0 == "[package]"); next }
    inpkg {
      i = index($0, "=")
      if (i > 0) {
        k = substr($0, 1, i - 1); gsub(/[ \t]/, "", k)
        if (k == key) { v = substr($0, i + 1); gsub(/^[ \t]+|[ \t\r]+$/, "", v); print v; exit }
      }
    }' "$1"
}

# Lines of a manifest that point at a crate of the repository with a version, or take it
# from the workspace table: `name = { path = "..", version = ".." }` / `{ workspace = true }`.
internal_lines() {
  grep -E '^[A-Za-z0-9_-]+[[:space:]]*=[[:space:]]*\{' "$1" |
    grep -E 'workspace[[:space:]]*=[[:space:]]*true|version[[:space:]]*=[[:space:]]*"' || true
}

main() {
  cd "$(git rev-parse --show-toplevel)"

  local channel=alpha dry=0 final=0 lock=1
  local -a force_list=()
  local -A bump_override=()
  while [ $# -gt 0 ]; do
    case $1 in
      --channel) channel=${2:?--channel needs alpha, beta or rc}; shift 2 ;;
      --dry-run) dry=1; shift ;;
      --final) final=1; shift ;;
      --no-lock) lock=0; shift ;;
      --force) force_list+=("${2:?--force needs a crate}"); shift 2 ;;
      --bump)
        local spec=${2:?--bump needs crate=level}
        bump_override[${spec%%=*}]=${spec#*=}
        shift 2
        ;;
      -h | --help) usage; return 0 ;;
      *) echo "prerelease: unknown argument $1" >&2; return 2 ;;
    esac
  done
  case $channel in alpha | beta | rc) ;; *) echo "prerelease: channel is alpha, beta or rc" >&2; return 2 ;; esac
  local k
  for k in "${!bump_override[@]}"; do
    case ${bump_override[$k]} in patch | minor | major) ;; *) echo "prerelease: --bump $k needs patch, minor or major" >&2; return 2 ;; esac
  done

  shopt -s nullglob
  local -a manifests=(crates/*/Cargo.toml crates/generated/*/Cargo.toml)
  local -a names=()
  local -A mpath=() fname=() cur=() deps_of=() ltag=() newv=() reason=()
  local m name ver raw
  for m in "${manifests[@]}"; do
    name=$(pkg_raw "$m" name)
    name=${name//\"/}
    [ -n "$name" ] || continue
    fname[$m]=$name
    raw=$(pkg_raw "$m" publish)
    case $raw in false | '[]') continue ;; esac
    ver=$(pkg_raw "$m" version)
    ver=${ver//\"/}
    if [ -z "$ver" ] || [[ $ver == *workspace* ]]; then
      echo "prerelease: $name has no explicit version in $m" >&2
      return 1
    fi
    names+=("$name")
    mpath[$name]=$m
    cur[$name]=$ver
  done
  mapfile -t names < <(printf '%s\n' "${names[@]}" | sort)
  local namelist="${names[*]}"

  local line key
  for name in "${names[@]}"; do
    while IFS= read -r line; do
      key=${line%%[[:space:]=]*}
      if [ "$key" != "$name" ] && [ -n "${mpath[$key]:-}" ]; then
        deps_of[$name]+=" $key"
      fi
    done < <(internal_lines "${mpath[$name]}")
  done

  local -a rows=()
  local lt st level why kind S changed progress d
  if [ "$final" = 1 ]; then
    for name in "${names[@]}"; do
      ltag[$name]=$(last_tag "$name")
      if [[ ${cur[$name]} == *-* ]]; then
        newv[$name]=$(base_of "${cur[$name]}")
        reason[$name]=final
      fi
    done
  else
    for name in "${names[@]}"; do
      lt=$(last_tag "$name")
      ltag[$name]=$lt
      if [ -z "$lt" ]; then
        reason[$name]=new
        continue
      fi
      why=""
      for k in "${force_list[@]+"${force_list[@]}"}"; do [ "$k" = "$name" ] && why=--force; done
      if [ -z "$why" ] && [ -n "${bump_override[$name]:-}" ]; then why=--bump; fi
      if [ -z "$why" ]; then
        changed=$(changed_lines "$lt" "$(dirname "${mpath[$name]}")" "$namelist")
        [ "$changed" -gt 0 ] && why=changed
      fi
      [ -n "$why" ] || continue
      st=$(last_stable_tag "$name")
      S=""
      [ -n "$st" ] && S=${st#"$name"-v}
      level=${bump_override[$name]:-}
      if [ -z "$level" ]; then
        level=patch
        if [ -n "$st" ]; then
          kind=$(commit_kind "$st" "$(dirname "${mpath[$name]}")")
          case $kind in
            breaking) if [ "${S%%.*}" = 0 ]; then level=minor; else level=major; fi ;;
            feat) if [ "${S%%.*}" = 0 ]; then level=patch; else level=minor; fi ;;
          esac
        fi
      fi
      newv[$name]=$(next_version "$S" "$level" "${cur[$name]}" "$channel")
      reason[$name]="$why ($level)"
    done

    # Everything that depends on a moved crate moves with it (patch level, no further
    # reading of its own commits): its requirement on a pre-release is exact, so its
    # manifest changes whatever its code does.
    progress=1
    while [ "$progress" = 1 ]; do
      progress=0
      for name in "${names[@]}"; do
        [ -z "${newv[$name]:-}" ] || continue
        [ "${reason[$name]:-}" != new ] || continue
        for d in ${deps_of[$name]:-}; do
          if [ -n "${newv[$d]:-}" ]; then
            st=$(last_stable_tag "$name")
            S=""
            [ -n "$st" ] && S=${st#"$name"-v}
            newv[$name]=$(next_version "$S" patch "${cur[$name]}" "$channel")
            reason[$name]="forced by $d"
            progress=1
            break
          fi
        done
      done
    done
  fi

  # The product: one number for the three crates that make it.
  local best="" anyp=0 p v
  for p in "${PRODUCT[@]}"; do
    [ -n "${cur[$p]:-}" ] || continue
    v=${newv[$p]:-${cur[$p]}}
    [ -z "${newv[$p]:-}" ] || anyp=1
    if [ -z "$best" ] || ver_gt "$v" "$best"; then best=$v; fi
  done
  if [ "$anyp" = 1 ]; then
    for p in "${PRODUCT[@]}"; do
      [ -n "${cur[$p]:-}" ] || continue
      if [ "${newv[$p]:-${cur[$p]}}" != "$best" ]; then
        newv[$p]=$best
        reason[$p]="product"
      fi
    done
  fi

  # The table.
  local moved=0
  printf '%s | %s | %s | %s | %s\n' crate "last tag" from to reason
  for name in "${names[@]}"; do
    if [ -n "${newv[$name]:-}" ]; then
      moved=$((moved + 1))
      printf '%s | %s | %s | %s | %s\n' "$name" "${ltag[$name]:--}" "${cur[$name]}" "${newv[$name]}" "${reason[$name]}"
    elif [ "${reason[$name]:-}" = new ]; then
      printf '%s | %s | %s | %s | %s\n' "$name" - "${cur[$name]}" "${cur[$name]}" "new (no tag, version kept)"
    fi
  done
  if [ "$moved" -eq 0 ]; then
    echo "no crate changed since its last tag"
    return 0
  fi
  [ -z "${newv[energyml-cli]:-}" ] || echo "product tag: v${newv[energyml-cli]}"

  # Prepare every file aside.
  local tmp
  tmp=$(mktemp -d)
  # Expanded now: at exit the function's local `tmp` no longer exists (set -u refuses it).
  # shellcheck disable=SC2064
  trap "rm -rf '$tmp'" EXIT
  local specf=$tmp/spec
  for name in "${!newv[@]}"; do printf '%s\t%s\n' "$name" "$(req_of "${newv[$name]}")"; done >"$specf"

  local -a files=("${manifests[@]}")
  [ ! -f Cargo.toml ] || files+=(Cargo.toml)
  local i=0 f out
  local -a outs=()
  for f in "${files[@]}"; do
    out=$tmp/$i.new
    awk -v spec="$specf" '
      BEGIN { while ((getline l < spec) > 0) { split(l, a, "\t"); req[a[1]] = a[2] } }
      {
        line = $0
        if (match(line, /^[A-Za-z0-9_-]+/)) {
          key = substr(line, RSTART, RLENGTH)
          if ((key in req) && line ~ /^[A-Za-z0-9_-]+[ \t]*=[ \t]*\{/ && line ~ /path[ \t]*=[ \t]*"/ && line ~ /version[ \t]*=[ \t]*"/)
            sub(/version[ \t]*=[ \t]*"[^"]*"/, "version = \"" req[key] "\"", line)
        }
        print line
      }' "$f" >"$tmp/$i.a"
    name=${fname[$f]:-}
    if [ -n "$name" ] && [ -n "${newv[$name]:-}" ]; then
      awk -v nv="${newv[$name]}" '
        /^\[/ { inpkg = ($0 == "[package]") }
        inpkg && !done && /^version[ \t]*=[ \t]*"/ { print "version = \"" nv "\""; done = 1; next }
        { print }' "$tmp/$i.a" >"$out"
    else
      cp "$tmp/$i.a" "$out"
    fi
    outs+=("$out")
    i=$((i + 1))
  done

  # Check what is about to be written: every requirement on a crate of the repository must
  # accept the version that crate will have, and the product must share one number.
  local bad=0 req target
  i=0
  for f in "${files[@]}"; do
    while IFS= read -r line; do
      key=${line%%[[:space:]=]*}
      [ -n "${mpath[$key]:-}" ] || continue
      [[ $line == *'workspace'*'true'* ]] && continue
      req=$(sed -n 's/.*version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' <<<"$line")
      target=${newv[$key]:-${cur[$key]}}
      if ! satisfies "$req" "$target"; then
        echo "prerelease: $f requires $key $req, which $target does not satisfy" >&2
        bad=1
      fi
    done < <(internal_lines "${outs[$i]}")
    i=$((i + 1))
  done
  local pv=""
  for p in "${PRODUCT[@]}"; do
    [ -n "${cur[$p]:-}" ] || continue
    v=${newv[$p]:-${cur[$p]}}
    if [ -n "$pv" ] && [ "$pv" != "$v" ]; then
      echo "prerelease: the product crates do not share one version ($pv, $v)" >&2
      bad=1
    fi
    pv=$v
  done
  if [ "$bad" = 1 ]; then
    echo "prerelease: nothing written" >&2
    return 1
  fi

  if [ "$dry" = 1 ]; then
    echo "dry run: nothing written"
    return 0
  fi
  i=0
  for f in "${files[@]}"; do
    cmp -s "${outs[$i]}" "$f" || cp "${outs[$i]}" "$f"
    i=$((i + 1))
  done
  if [ "$lock" = 1 ]; then
    cargo update --workspace --offline
    cargo metadata --offline --format-version 1 >/dev/null
  fi
  echo "written: review the diff, then commit (chore: prerelease ${newv[energyml-cli]:-<version>})"
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  main "$@"
fi

#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat >&2 <<'EOF'
Usage: scripts/ci-changed-scopes.sh <base> [head]

Lists the files changed between the merge base of <base> and <head> (default
HEAD) and prints which ci.yml jobs they reach, as GITHUB_OUTPUT lines:

  core=true|false   the root crate, its tests, its scripts or ci.yml itself
  app=true|false    app/, or anything core

A file is core unless it is on the short ignore list below. An empty diff is
treated as core, so a doubt always runs every job.
EOF
  exit 2
}

[ $# -ge 1 ] && [ $# -le 2 ] || usage
base=$1
head=${2:-HEAD}

reaches_core() {
  case "$1" in
    docs/backups.md | fern/openapi/dashboard.yml | .github/workflows/ci.yml) return 0 ;;
    app/* | docs/* | fern/* | .github/workflows/* | .github/ISSUE_TEMPLATE/* | .github/dependabot.yml) return 1 ;;
    */*) return 0 ;;
    *.md) return 1 ;;
    *) return 0 ;;
  esac
}

merge_base=$(git merge-base "$base" "$head")
core=false
app=false
count=0

while IFS= read -r -d '' path; do
  count=$((count + 1))
  case "$path" in
    app/*) app=true ;;
  esac
  if reaches_core "$path"; then
    core=true
    echo "core: $path" >&2
  else
    echo "not core: $path" >&2
  fi
done < <(git diff --name-only --no-renames -z "$merge_base" "$head")

if [ "$count" -eq 0 ]; then
  echo "no changed files between $merge_base and $head; treating the change as core" >&2
  core=true
fi
if [ "$core" = true ]; then
  app=true
fi

echo "core=$core"
echo "app=$app"

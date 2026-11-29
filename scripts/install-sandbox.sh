#!/bin/sh
set -eu

usage() {
    cat >&2 <<'EOF'
usage: scripts/install-sandbox.sh [--release] [--claude] [--keep] [--clean] [scenario ...]

Builds this checkout for Linux in a container, serves it as a release, and
installs it in new Ubuntu 24.04 containers that hold nothing of this machine
(org ADR-0008). Ollama runs in a container of its own.

Scenarios (all of them when none is named):
  bare      no Ollama: the install finishes, says what is missing, and puts
            rhebok on PATH
  ollama    Ollama reachable but no ollama program: the install pulls the
            embedding model and rhebok status finds it
  update    the newest GitHub release older than this build, then
            rhebok update to this build

  --release  build with the release profile (slower, what users get)
  --claude   install Claude Code in each container, so the plugin registers
  --keep     leave the containers running to look inside
  --clean    remove the cache volumes (cargo, Rust, build, Ollama models) and stop
EOF
    exit 2
}

docker="${DOCKER:-docker}"
profile=debug
claude=0
keep=0
scenarios=""
while [ $# -gt 0 ]; do
    case "$1" in
        --release) profile=release ;;
        --claude) claude=1 ;;
        --keep) keep=1 ;;
        --clean)
            "$docker" volume rm rhebok-sbx-cargo rhebok-sbx-rustup rhebok-sbx-target rhebok-sbx-ollama 2>/dev/null || true
            exit 0 ;;
        bare|ollama|update) scenarios="$scenarios $1" ;;
        -h|--help) usage ;;
        *) usage ;;
    esac
    shift
done
[ -n "$scenarios" ] || scenarios="bare ollama update"

"$docker" info >/dev/null 2>&1 || {
    echo "install-sandbox: the Docker daemon is not running; start Docker (or Rancher Desktop) first" >&2
    exit 1
}

cd "$(dirname "$0")/.."
case "$("$docker" info --format '{{.Architecture}}')" in
    aarch64|arm64) target=aarch64-unknown-linux-gnu ;;
    x86_64|amd64) target=x86_64-unknown-linux-gnu ;;
    *) echo "install-sandbox: unsupported Docker architecture" >&2; exit 1 ;;
esac
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
net=rhebok-sbx
ollama=rhebok-sbx-ollama
release=rhebok-sbx-release
rel="http://$release:8000"
out="$(mktemp -d)"
failures=0

cleanup() {
    rm -rf "$out"
    if [ "$keep" = 0 ]; then
        for c in $("$docker" ps -aq --filter name=rhebok-sbx-); do
            "$docker" rm -f "$c" >/dev/null 2>&1 || true
        done
        "$docker" network rm "$net" >/dev/null 2>&1 || true
    fi
}
trap cleanup EXIT

step() { printf '\n==> %s\n' "$*"; }

step "build rhebok $version ($profile) for $target"
flag=""
[ "$profile" = release ] && flag=--release
git ls-files -z --cached --others --exclude-standard |
    tar --null -T - -cf - |
    "$docker" run --rm -i \
        -v rhebok-sbx-cargo:/root/.cargo -v rhebok-sbx-rustup:/root/.rustup \
        -v rhebok-sbx-target:/target \
        -e CARGO_TARGET_DIR=/target -e FLAG="$flag" -e PROFILE="$profile" \
        ubuntu:24.04 sh -c '
set -eu
mkdir -p /src && tar -xf - -C /src && cd /src
export DEBIAN_FRONTEND=noninteractive PATH=/root/.cargo/bin:$PATH
apt-get update -qq >/dev/null
apt-get install -y -qq build-essential pkg-config libssl-dev curl ca-certificates git python3 >/dev/null
command -v rustup >/dev/null || curl -fsSL https://sh.rustup.rs | sh -s -- -y -q --profile minimal --default-toolchain none >/dev/null
rustup -q default stable >/dev/null 2>&1
scripts/fetch-lbug.sh >/dev/null
cargo build --locked -q $FLAG
cp "/target/$PROFILE/rhebok" /target/rhebok-out
' >&2
"$docker" create --name rhebok-sbx-copy -v rhebok-sbx-target:/target ubuntu:24.04 true >/dev/null
"$docker" cp rhebok-sbx-copy:/target/rhebok-out "$out/rhebok" >/dev/null
"$docker" rm rhebok-sbx-copy >/dev/null

step "package it as a release"
mkdir -p "$out/srv/releases" "$out/srv/assets"
tar -czf "$out/srv/assets/rhebok-$target.tar.gz" -C "$out" rhebok
(cd "$out/srv/assets" && {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "rhebok-$target.tar.gz"
    else shasum -a 256 "rhebok-$target.tar.gz"; fi
} >"rhebok-$target.sha256")
cp scripts/install.sh "$out/srv/assets/install.sh"
cat >"$out/srv/releases/latest" <<EOF
{"tag_name":"v$version","html_url":"$rel/","assets":[
 {"name":"rhebok-$target.tar.gz","url":"$rel/assets/rhebok-$target.tar.gz"},
 {"name":"rhebok-$target.sha256","url":"$rel/assets/rhebok-$target.sha256"},
 {"name":"install.sh","url":"$rel/assets/install.sh"}]}
EOF

step "start the sandbox network, the release server and Ollama"
"$docker" network create "$net" >/dev/null 2>&1 || true
"$docker" rm -f "$release" >/dev/null 2>&1 || true
"$docker" create --name "$release" --network "$net" python:3-alpine \
    python -m http.server -d /srv 8000 >/dev/null
"$docker" cp "$out/srv" "$release:/" >/dev/null
"$docker" start "$release" >/dev/null
if ! "$docker" ps --format '{{.Names}}' | grep -qx "$ollama"; then
    "$docker" rm -f "$ollama" >/dev/null 2>&1 || true
    "$docker" run -d --name "$ollama" --network "$net" \
        -v rhebok-sbx-ollama:/root/.ollama ollama/ollama:latest >/dev/null
fi

user_container() {
    name="rhebok-sbx-user-$1"
    "$docker" rm -f "$name" >/dev/null 2>&1 || true
    "$docker" run -d --name "$name" --network "$net" ubuntu:24.04 sleep infinity >/dev/null
    "$docker" exec -e CLAUDE="$claude" "$name" sh -c '
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq >/dev/null
apt-get install -y -qq curl ca-certificates socat >/dev/null
if [ "$CLAUDE" = 1 ]; then
    apt-get install -y -qq nodejs npm >/dev/null 2>&1
    npm install -g -s @anthropic-ai/claude-code >/dev/null 2>&1
fi
useradd -m -s /bin/bash u
' >&2
    echo "$name"
}

forward_ollama() {
    "$docker" exec -d "$1" socat TCP-LISTEN:11434,fork,reuseaddr "TCP:$ollama:11434"
    sleep 1
}

as_user() {
    c="$1"
    shift
    "$docker" exec -u u -w /home/u -e SHELL=/bin/bash "$c" bash -c "$*"
}

check() {
    what="$1"
    shift
    if "$@" >/dev/null 2>&1; then
        echo "PASS  $what"
    else
        echo "FAIL  $what"
        failures=$((failures + 1))
    fi
}

install_line="curl -fsSL $rel/assets/install.sh | RHEBOK_RELEASE_BASE=$rel/assets sh -s -- --yes"

scenario_bare() {
    c="$(user_container bare)"
    as_user "$c" "$install_line" >"$out/bare.log" 2>&1 && ok=1 || ok=0
    cat "$out/bare.log"
    check "bare: the installer exits 0 without Ollama" test "$ok" = 1
    check "bare: it says Ollama is missing and where to get it" grep -q "ollama.com" "$out/bare.log"
    check "bare: a new login shell finds rhebok" as_user "$c" "bash -lic 'command -v rhebok'"
    check "bare: rhebok --version in a new shell reports $version" \
        as_user "$c" "bash -lic 'rhebok --version' | grep -qx 'rhebok $version'"
}

scenario_ollama() {
    c="$(user_container ollama)"
    forward_ollama "$c"
    as_user "$c" "$install_line" >"$out/ollama.log" 2>&1 && ok=1 || ok=0
    cat "$out/ollama.log"
    check "ollama: the installer exits 0" test "$ok" = 1
    check "ollama: no warning about a missing ollama program" \
        sh -c "! grep -q 'cannot run .ollama pull' '$out/ollama.log'"
    as_user "$c" "~/.local/bin/rhebok status" >"$out/ollama-status.log" 2>&1 || true
    grep '^ollama:' "$out/ollama-status.log" || true
    check "ollama: rhebok status finds the embedding model" \
        grep -q '^ollama: .*present' "$out/ollama-status.log"
}

scenario_update() {
    c="$(user_container update)"
    forward_ollama "$c"
    previous="$(curl -fsSL 'https://api.github.com/repos/Stellenbosch-Technologies/rhebok/releases?per_page=10' |
        sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | grep -vx "v$version" | head -1)"
    [ -n "$previous" ] || { echo "FAIL  update: no published release older than $version"; failures=$((failures + 1)); return; }
    gh="https://github.com/Stellenbosch-Technologies/rhebok/releases/download/$previous"
    as_user "$c" "curl -fsSL $gh/install.sh | RHEBOK_RELEASE_BASE=$gh sh -s -- --yes" \
        >"$out/update-before.log" 2>&1 || true
    echo "installed $previous: $(as_user "$c" '~/.local/bin/rhebok --version' 2>&1)"
    as_user "$c" "RHEBOK_RELEASE_API=$rel ~/.local/bin/rhebok update" >"$out/update.log" 2>&1 && ok=1 || ok=0
    cat "$out/update.log"
    check "update: rhebok update exits 0" test "$ok" = 1
    check "update: the installed program now reports $version" \
        as_user "$c" "~/.local/bin/rhebok --version | grep -qx 'rhebok $version'"
    check "update: rhebok update --check then reports nothing newer" \
        as_user "$c" "! RHEBOK_RELEASE_API=$rel ~/.local/bin/rhebok update --check | grep -q 'run .rhebok update.'"
}

for s in $scenarios; do
    step "scenario: $s"
    "scenario_$s"
done

step "summary"
if [ "$failures" -gt 0 ]; then
    echo "$failures check(s) failed"
    exit 1
fi
echo "every check passed"

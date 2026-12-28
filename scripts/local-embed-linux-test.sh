#!/bin/sh
set -eu

usage() {
    cat >&2 <<'USAGE'
usage: scripts/local-embed-linux-test.sh [--keep] <rhebok binary for Linux>

Runs local embedding with the real EmbeddingGemma-2 model in a new
ubuntu:24.04 container, by the steps docs/configuration.md gives, and compares
its vectors with the stored Ollama reference. Downloads about 1.1 GB and needs
about 3 GB of free memory.

  --keep  leave the container running to look inside
USAGE
    exit 2
}

keep=0
binary=""
while [ $# -gt 0 ]; do
    case "$1" in
        --keep) keep=1 ;;
        -*) usage ;;
        *) [ -z "$binary" ] || usage; binary="$1" ;;
    esac
    shift
done
[ -f "$binary" ] || usage

ort_version=1.32.0
ort_sha_aarch64=81a46251dd90da4122f4b9ceb4433f836fbc79ee1eddffca7c09033af81a1939
ort_sha_x64=bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503

docker_cmd="${DOCKER:-docker}"
root="$(cd "$(dirname "$0")/.." && pwd)"
box="rhebok-local-embed-$$"
cleanup() {
    if [ "$keep" = 1 ]; then
        echo "left running: $box"
    else
        "$docker_cmd" rm -f "$box" >/dev/null 2>&1 || true
    fi
}
trap cleanup EXIT

"$docker_cmd" run -d --name "$box" ubuntu:24.04 sleep infinity >/dev/null
"$docker_cmd" cp "$binary" "$box:/usr/local/bin/rhebok" >/dev/null
"$docker_cmd" cp "$root/tests/fixtures/gemma2-ollama-reference.json" "$box:/reference.json" >/dev/null
"$docker_cmd" cp "$root/scripts/local-embed-agreement.py" "$box:/agreement.py" >/dev/null

"$docker_cmd" exec -i -e ORT_VERSION="$ort_version" -e ORT_SHA_AARCH64="$ort_sha_aarch64" \
    -e ORT_SHA_X64="$ort_sha_x64" "$box" sh -s <<'ROOT'
set -eu
step() { printf '\n==> %s\n' "$*"; }
step "system: $(uname -m), $(ldd --version | head -1), $(nproc) CPUs"
chmod 755 /usr/local/bin/rhebok
chmod 644 /reference.json /agreement.py
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq curl ca-certificates python3 >/dev/null
useradd -m -s /bin/bash u
rhebok --version

step "without ONNX Runtime the install stops before it downloads"
if su - u -c 'rhebok install --yes --embed-backend local' >/tmp/refused.log 2>&1; then
    cat /tmp/refused.log
    echo "FAIL: the install succeeded without ONNX Runtime"
    exit 1
fi
grep -q 'ONNX Runtime is needed for local embedding' /tmp/refused.log || {
    cat /tmp/refused.log
    echo "FAIL: the install did not name ONNX Runtime"
    exit 1
}
tail -1 /tmp/refused.log

step "install ONNX Runtime $ORT_VERSION as the docs say"
case "$(uname -m)" in
    aarch64) part=aarch64 sha="$ORT_SHA_AARCH64" ;;
    x86_64) part=x64 sha="$ORT_SHA_X64" ;;
esac
name="onnxruntime-linux-$part-$ORT_VERSION"
curl -fsSL -o /tmp/ort.tgz \
    "https://github.com/microsoft/onnxruntime/releases/download/v$ORT_VERSION/$name.tgz"
echo "$sha  /tmp/ort.tgz" | sha256sum -c -
tar -xzf /tmp/ort.tgz -C /tmp
cp -P "/tmp/$name"/lib/libonnxruntime.so* /usr/local/lib/
ls -l /usr/local/lib/libonnxruntime.so*
ROOT

"$docker_cmd" exec -i -u u -w /home/u -e HOME=/home/u "$box" sh -s <<'USER'
set -eu
step() { printf '\n==> %s\n' "$*"; }
fail() { echo "FAIL: $*"; rhebok status || true; exit 1; }
prompt() {
    printf '{"session_id":"s","cwd":"/home/u","hook_event_name":"UserPromptSubmit","prompt":"%s"}' "$1" |
        rhebok hook prompt 2>/tmp/hook.err
}
db="$HOME/.local/share/rhebok/db"

step "rhebok install --embed-backend local"
rhebok install --yes --embed-backend local
rhebok config check

mkdir -p ~/notes
printf '# Billing deploys\n\nWe drain the green pool for ninety seconds before the cutover to the new billing release.\n' > ~/notes/deploys.md
printf '# Sourdough\n\nFeed the starter at a 1:5:5 ratio every evening.\n' > ~/notes/sourdough.md
rhebok config set sources '["~/notes"]'

step "index with the local model"
rhebok index

step "a cold prompt says the model is loading, and a later one gets context"
out="$(prompt 'how long do we drain the green pool before the billing cutover?')"
cat /tmp/hook.err
if [ -z "$out" ]; then
    grep -q 'local embedding model is loading' /tmp/hook.err || fail "a silent cold prompt"
fi
tries=0
until python3 /agreement.py --ready "$db.embed.sock"; do
    tries=$((tries + 1))
    [ "$tries" -lt 60 ] || fail "the embed process never answered"
    sleep 1
done
echo "ready after about ${tries}s"
out="$(prompt 'how long do we drain the green pool before the billing cutover?')"
cat /tmp/hook.err
printf '%s\n' "$out" | grep -q 'deploys.md' || fail "the warm prompt did not get deploys.md"
echo "the warm prompt got deploys.md"

step "vectors agree with Ollama's"
python3 /agreement.py "$db.embed.sock" /reference.json

step "a search with no shared words finds the right note"
rhebok search 'looking after bread yeast' | tee /tmp/search.out
grep -m1 -oE '(deploys|sourdough)\.md' /tmp/search.out | grep -q sourdough || fail "search put another note first"

step "status and doctor"
rhebok status
rhebok doctor || fail "doctor reported a problem"

step "PASS: local embedding works on $(uname -m) Linux"
USER

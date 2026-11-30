#!/usr/bin/env bash
set -euo pipefail

state_dir="${RUNNER_TEMP:?RUNNER_TEMP must name a temp directory}/free-runner-disk"
wait_limit_seconds="${FREE_RUNNER_DISK_WAIT_LIMIT:-600}"
unused_toolchains=(
  /usr/local/lib/android
  /usr/share/dotnet
  /opt/ghc
  /usr/local/share/boost
  /usr/share/swift
  /opt/hostedtoolcache/CodeQL
)

report_free_space() {
  echo "free-runner-disk: $1: $(df -h / | tail -1)"
}

start_removal() {
  mkdir -p "$state_dir"
  rm -f "$state_dir/exit-status" "$state_dir/exit-status.part"
  report_free_space "before the removal"
  nohup bash -c '
    removals=()
    for toolchain in "${@:2}"; do
      sudo rm -rf "$toolchain" &
      removals+=("$!")
    done
    status=0
    for removal in "${removals[@]}"; do
      wait "$removal" || status=$?
    done
    echo "$status" > "$1/exit-status.part"
    mv "$1/exit-status.part" "$1/exit-status"
  ' remove-unused-toolchains "$state_dir" "${unused_toolchains[@]}" \
    > "$state_dir/log" 2>&1 < /dev/null &
  echo "$!" > "$state_dir/pid"
  echo "free-runner-disk: removing ${unused_toolchains[*]} in the background as pid $!"
}

fail() {
  [ -f "$state_dir/log" ] && cat "$state_dir/log"
  echo "::error::$1"
  exit 1
}

wait_for_removal() {
  [ -f "$state_dir/pid" ] || fail "the toolchain removal was never started: run $0 start first"
  report_free_space "before waiting"
  local pid waited=0
  pid="$(cat "$state_dir/pid")"
  until [ -f "$state_dir/exit-status" ]; do
    kill -0 "$pid" 2> /dev/null || [ -f "$state_dir/exit-status" ] \
      || fail "the toolchain removal (pid $pid) died without recording an exit status"
    [ "$waited" -lt "$wait_limit_seconds" ] \
      || fail "the toolchain removal did not finish within ${wait_limit_seconds}s"
    sleep 1
    waited=$((waited + 1))
  done
  echo "free-runner-disk: waited ${waited}s for the removal"
  local status
  status="$(cat "$state_dir/exit-status")"
  [ "$status" = 0 ] || fail "the toolchain removal failed with exit status $status"
  cat "$state_dir/log"
  report_free_space "after the removal"
}

case "${1:-}" in
  start) start_removal ;;
  wait) wait_for_removal ;;
  *)
    echo "usage: $0 start|wait" >&2
    exit 2
    ;;
esac

#!/usr/bin/env bash
# Builds every external extension for this machine and checks that it answers pi's `initialize` request.
# Runs on Bash 3.2, which macOS ships.
set -euo pipefail

if [ $# -ne 1 ]; then
  echo "usage: scripts/check-external.sh <external.json>" >&2
  exit 2
fi
catalog="$1"
scripts="$(cd "$(dirname "$0")" && pwd)"
target="$(rustc -vV | sed -n 's/^host: //p')"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# An extension that exits early must fail its check, not stop this script.
trap '' PIPE

initialize="$(jq -cn --arg dir "$work" '{jsonrpc: "2.0", id: 1, method: "initialize", params: {
  protocolVersion: 1, piVersion: "0.13.9", cwd: $dir, agentDir: $dir, extensionPath: "native:check/check",
  platform: "linux", mode: "rpc", hasUI: false, flags: {}, features: []}}')"

names="$(jq -r '.[].name' "$catalog")"
for name in $names; do
  bash "$scripts/build-external.sh" "$catalog" "$name" "$target" "$work/$name"
  binary="$(jq -r --arg name "$name" '.[] | select(.name == $name) | .binary' "$catalog")"
  args=()
  while IFS= read -r arg; do
    args+=("$arg")
  done < <(jq -r --arg name "$name" '.[] | select(.name == $name) | .args[]' "$catalog" | tr -d '\r')
  tar -C "$work/$name" -xzf "$work/$name/$binary-$target.tar.gz"
  mkfifo "$work/$name/stdin" "$work/$name/stdout"
  "$work/$name/$binary" ${args[@]+"${args[@]}"} < "$work/$name/stdin" > "$work/$name/stdout" &
  pid=$!
  exec 3> "$work/$name/stdin" 4< "$work/$name/stdout"
  printf '%s\n' "$initialize" >&3 || true
  answer=
  while IFS= read -r -t 10 line <&4; do
    if jq -e '.id == 1 and has("result")' <<< "$line" > /dev/null 2>&1; then
      answer="$line"
      break
    fi
  done
  kill "$pid" 2> /dev/null || true
  wait "$pid" 2> /dev/null || true
  exec 3>&- 4<&-
  [ -n "$answer" ] || { echo "check-external: $name did not answer initialize" >&2; exit 1; }
  echo "ok: $name"
done

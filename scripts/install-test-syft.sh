#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
registry="$root/spec/test-tool-downloads.json"
destination=${1:-"${HOME:?}/.local/bin"}
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT HUP INT TERM

test "$(uname -s)" = Linux && test "$(uname -m)" = x86_64 || {
  echo "the pinned Syft installer supports Linux x86-64" >&2
  exit 2
}

entry() {
  jq -er --arg name "$1" '.entries[] | select(.id == "syft-linux-amd64") | .[$name]' "$registry"
}
version=$(entry version)
url=$(entry source_url)
sha256=$(entry artifact_sha256)
archive="$temporary/syft.tar.gz"

case "$destination" in /*) ;; *) echo "destination must be absolute" >&2; exit 2 ;; esac
case "$sha256" in *[!0-9a-f]*|'') echo "invalid Syft digest" >&2; exit 2 ;; esac
test "${#sha256}" -eq 64 || { echo "invalid Syft digest length" >&2; exit 2; }

curl --fail --location --silent --show-error --output "$archive" "$url"
printf '%s  %s\n' "$sha256" "$archive" | sha256sum --check --status
mkdir -p "$destination"
tar -xzf "$archive" -C "$temporary" syft
install -m 0755 "$temporary/syft" "$destination/syft"
version_output=$("$destination/syft" version)
case "$version_output" in *"$version"*) ;; *) echo "installed Syft version does not match the registry" >&2; exit 1 ;; esac

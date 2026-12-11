#!/bin/bash
# LiteGif installer for macOS (Apple Silicon and Intel).
#
#   curl -fsSL https://emilianostack.github.io/litegif/install.sh | bash
#
# Why: LiteGif has no paid Apple Developer ID, so macOS Gatekeeper blocks the app when it is
# downloaded with a browser (the browser marks it "quarantined"). Files fetched by curl are not
# quarantined, so this script installs the official release from GitHub and opens it normally.
# It checks the SHA-256 against the release's SHA256SUMS.txt before installing.
#
# Options (environment variables):
#   LITEGIF_VERSION=0.4.4     install this version instead of the latest one
#   LITEGIF_DIR=~/Applications install somewhere else (default: /Applications, or
#                             ~/Applications when /Applications is not writable)
#   LITEGIF_NO_OPEN=1         do not open LiteGif at the end
#
# Everything runs inside main(), so a partially downloaded script does nothing.

set -euo pipefail

REPO="emilianostack/litegif"
tmp=""

say() { printf '\033[1m[LiteGif]\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m[LiteGif] error:\033[0m %s\n' "$*" >&2; exit 1; }

detect_arch() {
  # `uname -m` says x86_64 inside a Rosetta shell; hw.optional.arm64 tells the real chip.
  if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = "1" ]; then
    echo arm64
  else
    case "$(uname -m)" in
      arm64) echo arm64 ;;
      x86_64) echo x64 ;;
      *) die "unsupported processor: $(uname -m)" ;;
    esac
  fi
}

latest_version() {
  # /releases/latest redirects to /releases/tag/vX.Y.Z (no GitHub API rate limit).
  local url
  url="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest")" \
    || die "could not reach github.com"
  case "$url" in
    */tag/v*) echo "${url##*/tag/v}" ;;
    *) die "could not find the latest release (got $url)" ;;
  esac
}

main() {
  [ "$(uname -s)" = "Darwin" ] || die "this installer is for macOS; see https://emilianostack.github.io/litegif/"

  local arch version base asset dest app expected actual
  arch="$(detect_arch)"
  version="${LITEGIF_VERSION:-$(latest_version)}"
  version="${version#v}"
  base="https://github.com/$REPO/releases/download/v$version"
  asset="LiteGif-$version-macos-$arch-portable.zip"

  if [ -n "${LITEGIF_DIR:-}" ]; then
    dest="$LITEGIF_DIR"
  elif [ -w /Applications ]; then
    dest="/Applications"
  else
    dest="$HOME/Applications"
  fi
  app="$dest/LiteGif.app"

  say "installing LiteGif $version ($arch) into $dest"
  tmp="$(mktemp -d "${TMPDIR:-/tmp}/litegif-install.XXXXXX")"
  trap 'rm -rf "$tmp"' EXIT

  say "downloading $asset"
  curl -fL --progress-bar -o "$tmp/$asset" "$base/$asset" || die "download failed: $base/$asset"
  curl -fsSL -o "$tmp/SHA256SUMS.txt" "$base/SHA256SUMS.txt" || die "could not download SHA256SUMS.txt"

  expected="$(awk -v f="$asset" '$2 == f || $2 == "*"f { print $1 }' "$tmp/SHA256SUMS.txt")"
  actual="$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')"
  [ -n "$expected" ] || die "$asset is not listed in SHA256SUMS.txt"
  [ "$expected" = "$actual" ] || die "SHA-256 mismatch for $asset (expected $expected, got $actual)"
  say "SHA-256 OK"

  ditto -x -k "$tmp/$asset" "$tmp/unpacked"
  local src
  src="$(find "$tmp/unpacked" -maxdepth 2 -name LiteGif.app -type d | head -n 1)"
  [ -n "$src" ] || die "LiteGif.app not found inside $asset"

  if pgrep -x litegif >/dev/null 2>&1; then
    say "closing the running LiteGif"
    osascript -e 'quit app "LiteGif"' >/dev/null 2>&1 || true
    sleep 2
    pkill -x litegif >/dev/null 2>&1 || true
  fi

  mkdir -p "$dest"
  rm -rf "$app"
  ditto "$src" "$app"
  # Belt and braces: drop any quarantine flag so Gatekeeper does not block the first launch.
  xattr -dr com.apple.quarantine "$app" 2>/dev/null || true

  "$app/Contents/MacOS/litegif" --check </dev/null >/dev/null || die "installed app failed its self-check"
  say "installed: $app"
  say "on the first recording, allow Screen Recording in System Settings > Privacy & Security, then reopen LiteGif"

  if [ -z "${LITEGIF_NO_OPEN:-}" ]; then
    open "$app"
  fi
}

main "$@"

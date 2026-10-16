#!/bin/sh
# winks installer for Linux and macOS.
#
#   curl -fsSL https://raw.githubusercontent.com/WillCraig/winks-cli/main/install.sh | sh
#
# Environment:
#   WINKS_VERSION      Release tag to install, e.g. v0.1.0 (default: latest release)
#   WINKS_INSTALL_DIR  Install directory (default: ~/.local/bin)
set -eu

REPO="WillCraig/winks-cli"
INSTALL_DIR="${WINKS_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${WINKS_VERSION:-}"

say() { printf 'winks-install: %s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "required command not found: $1"; }

need uname
need tar
need mkdir

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL --proto '=https' --tlsv1.2 -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -q --https-only -O "$2" "$1"; }
else
  die "curl or wget is required"
fi

case "$(uname -s)" in
  Linux) os="unknown-linux-gnu" ;;
  Darwin) os="apple-darwin" ;;
  *) die "unsupported OS: $(uname -s) (build from source with cargo)" ;;
esac

case "$(uname -m)" in
  x86_64 | amd64) arch="x86_64" ;;
  aarch64 | arm64) arch="aarch64" ;;
  *) die "unsupported CPU: $(uname -m) (build from source with cargo)" ;;
esac

# Rosetta: prefer the native arm64 build on Apple silicon.
if [ "$os" = "apple-darwin" ] && [ "$arch" = "x86_64" ] && \
   [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = "1" ]; then
  arch="aarch64"
fi

target="${arch}-${os}"
archive="winks-${target}.tar.gz"

if [ -n "$VERSION" ]; then
  case "$VERSION" in v*) ;; *) VERSION="v$VERSION" ;; esac
  base="https://github.com/${REPO}/releases/download/${VERSION}"
else
  base="https://github.com/${REPO}/releases/latest/download"
fi

tmp="$(mktemp -d 2>/dev/null || mktemp -d -t winks)"
trap 'rm -rf "$tmp"' EXIT INT TERM

say "downloading ${archive} (${VERSION:-latest})"
fetch "${base}/${archive}" "${tmp}/${archive}" || die "download failed: ${base}/${archive}"
fetch "${base}/SHA256SUMS" "${tmp}/SHA256SUMS" || die "download failed: ${base}/SHA256SUMS"

expected="$(awk -v f="$archive" '$2 == f || $2 == "*"f { print $1 }' "${tmp}/SHA256SUMS")"
[ -n "$expected" ] || die "${archive} is not listed in SHA256SUMS"
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "${tmp}/${archive}" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
  actual="$(shasum -a 256 "${tmp}/${archive}" | awk '{print $1}')"
else
  die "sha256sum or shasum is required to verify the download"
fi
[ "$expected" = "$actual" ] || die "checksum mismatch for ${archive}"
say "checksum OK"

tar -xzf "${tmp}/${archive}" -C "$tmp" winks
mkdir -p "$INSTALL_DIR"
if command -v install >/dev/null 2>&1; then
  install -m 755 "${tmp}/winks" "${INSTALL_DIR}/winks"
else
  cp "${tmp}/winks" "${INSTALL_DIR}/winks" && chmod 755 "${INSTALL_DIR}/winks"
fi

say "installed $("${INSTALL_DIR}/winks" --version 2>/dev/null || echo winks) to ${INSTALL_DIR}/winks"
case ":${PATH}:" in
  *":${INSTALL_DIR}:"*) ;;
  *) say "${INSTALL_DIR} is not on your PATH. Add this to your shell profile:"
     say "  export PATH=\"${INSTALL_DIR}:\$PATH\"" ;;
esac

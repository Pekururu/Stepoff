#!/usr/bin/env bash
set -euo pipefail

REPO="Pekururu/Stepoff"
ASSET="stepoff-linux-x86_64.tar.gz"
CHECKSUMS="SHA256SUMS.txt"

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "Error: This installer is for Linux only." >&2
  exit 1
fi

ARCH="$(uname -m)"
if [[ "$ARCH" != "x86_64" ]]; then
  echo "Error: Unsupported architecture '$ARCH' (only x86_64 is currently provided)." >&2
  exit 1
fi

download() {
  local url="$1"
  local dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$dest"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" "$url"
  else
    echo "Error: Please install curl or wget first." >&2
    exit 1
  fi
}

if [[ -n "${STEPOFF_VERSION:-}" ]]; then
  TAG="${STEPOFF_VERSION#v}"
  BASE_URL="https://github.com/${REPO}/releases/download/v${TAG}"
  echo "Downloading Stepoff v${TAG}..."
else
  BASE_URL="https://github.com/${REPO}/releases/latest/download"
  echo "Downloading the latest Stepoff release..."
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

download "${BASE_URL}/${ASSET}" "${TMP_DIR}/${ASSET}"
download "${BASE_URL}/${CHECKSUMS}" "${TMP_DIR}/${CHECKSUMS}"

if command -v sha256sum >/dev/null 2>&1; then
  echo "Verifying SHA-256 checksum..."
  expected="$(grep -E "[[:space:]]+${ASSET}\$" "${TMP_DIR}/${CHECKSUMS}" || true)"
  if [[ -z "$expected" ]]; then
    echo "Error: ${ASSET} not found in ${CHECKSUMS}." >&2
    exit 1
  fi
  (
    cd "$TMP_DIR"
    printf '%s\n' "$expected" | sha256sum -c -
  )
else
  echo "Warning: sha256sum not found; skipping checksum verification." >&2
fi

tar -xzf "${TMP_DIR}/${ASSET}" -C "$TMP_DIR"
bash "${TMP_DIR}/stepoff-linux-x86_64/install.sh"

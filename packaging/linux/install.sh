#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
APP_DIR="$DATA_DIR/applications"
ICON_DIR="$DATA_DIR/icons/hicolor/256x256/apps"

if [[ ! -f "$SCRIPT_DIR/stepoff" ]]; then
  echo "Error: stepoff binary not found next to install.sh" >&2
  exit 1
fi

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"

# Atomic install so updating while Stepoff is running does not fail with ETXTBSY.
cp "$SCRIPT_DIR/stepoff" "$BIN_DIR/.stepoff.new"
chmod 755 "$BIN_DIR/.stepoff.new"
mv -f "$BIN_DIR/.stepoff.new" "$BIN_DIR/stepoff"

install -m 644 "$SCRIPT_DIR/stepoff.png" "$ICON_DIR/stepoff.png"

sed "s|^Exec=stepoff$|Exec=$BIN_DIR/stepoff|" \
  "$SCRIPT_DIR/stepoff.desktop" > "$APP_DIR/stepoff.desktop"
chmod 644 "$APP_DIR/stepoff.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Stepoff installed to $BIN_DIR/stepoff"
echo "Desktop entry installed to $APP_DIR/stepoff.desktop"

case ":${PATH:-}:" in
  *":$BIN_DIR:"*) ;;
  *)
    echo
    echo "Note: $BIN_DIR is not in your PATH. Launch Stepoff from your application menu,"
    echo "or add this line to your shell profile:"
    echo "  export PATH=\"$BIN_DIR:\$PATH\""
    ;;
esac

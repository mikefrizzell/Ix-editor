#!/usr/bin/env sh
set -eu

REPO_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
INSTALL_DIR="${IX_INSTALL_DIR:-$HOME/.local/bin}"
TARGET="$INSTALL_DIR/ix"

if [ "${1:-}" = "--uninstall" ]; then
    if [ -f "$TARGET" ]; then
        rm -f "$TARGET"
        echo "Removed $TARGET"
    else
        echo "No ix binary found at $TARGET"
    fi
    exit 0
fi

echo "Building ix (release)..."
cargo build --release --manifest-path "$REPO_DIR/Cargo.toml" -p ix-tui --locked

BIN="$REPO_DIR/target/release/ix"
if [ ! -f "$BIN" ]; then
    echo "Error: expected binary at $BIN" >&2
    exit 1
fi

mkdir -p "$INSTALL_DIR"
cp "$BIN" "$TARGET"
chmod 755 "$TARGET"

echo "Installed ix to $TARGET"

case ":$PATH:" in
    *":$INSTALL_DIR:"*)
        echo "Run 'ix [path-to-garden]' from any terminal."
        ;;
    *)
        echo "Note: $INSTALL_DIR is not in your PATH."
        echo "Add this to your shell config:"
        echo "  export PATH=\"$INSTALL_DIR:\$PATH\""
        ;;
esac

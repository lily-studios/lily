#!/usr/bin/env bash
set -euo pipefail

PROJECT_DIR="/Users/allen/Documents/GitHub/Organization/Lily Studios/lily/bot"
TARGET="aarch64-apple-darwin"
TOOLCHAIN="stable-aarch64-apple-darwin"
BREW="/opt/homebrew/bin/brew"

echo "============================================================"
echo " Lily v2 — Apple Silicon Opus Repair"
echo "============================================================"

if [[ "$(uname -m)" != "arm64" || "$(arch)" != "arm64" ]]; then
    echo "Restarting under native ARM64..."
    exec arch -arm64 /bin/zsh "$0" "$@"
fi

cd "$PROJECT_DIR"

if [[ ! -f Cargo.toml ]]; then
    echo "ERROR: Cargo.toml not found in $PROJECT_DIR"
    exit 1
fi

if [[ ! -x "$BREW" ]]; then
    echo "ERROR: Apple Silicon Homebrew was not found at $BREW"
    exit 1
fi

export PATH="/opt/homebrew/bin:/opt/homebrew/sbin:$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin"

echo "[1/8] Installing native ARM64 macOS packages..."
arch -arm64 "$BREW" install opus pkgconf cmake

echo "[2/8] Installing native ARM64 stable Rust..."
rustup toolchain install "$TOOLCHAIN" \
    --profile minimal \
    --component clippy \
    --component rust-analyzer \
    --component rust-src \
    --component rustfmt
rustup override set "$TOOLCHAIN"

echo "[3/8] Removing vendored/Intel Opus environment overrides..."
unset OPUS_BUNDLED || true
unset LIBOPUS_BUNDLED || true
unset OPUS_STATIC || true
unset LIBOPUS_STATIC || true
unset CC || true
unset CXX || true
unset AR || true
unset CFLAGS || true
unset CXXFLAGS || true
unset CPPFLAGS || true
unset LDFLAGS || true
unset CMAKE_TOOLCHAIN_FILE || true
unset CMAKE_GENERATOR || true

echo "[4/8] Writing Mac-only Cargo config..."
mkdir -p .cargo
if [[ -f .cargo/config.toml ]]; then
    cp .cargo/config.toml .cargo/config.toml.before-mac-fix
fi

cat > .cargo/config.toml <<'CFG'
[build]
target = "aarch64-apple-darwin"

[env]
MACOSX_DEPLOYMENT_TARGET = { value = "11.0", force = true }
CMAKE_OSX_DEPLOYMENT_TARGET = { value = "11.0", force = true }
CMAKE_OSX_ARCHITECTURES = { value = "arm64", force = true }

CC = { value = "/usr/bin/clang", force = true }
CXX = { value = "/usr/bin/clang++", force = true }

OPUS_LIB_DIR = { value = "/opt/homebrew/opt/opus", force = true }
LIBOPUS_LIB_DIR = { value = "/opt/homebrew/opt/opus", force = true }

OPUS_NO_PKG = { value = "1", force = true }
LIBOPUS_NO_PKG = { value = "1", force = true }
CFG

echo "[5/8] Removing bundled Opus features from Cargo.toml..."
cp Cargo.toml Cargo.toml.before-mac-fix

python3 <<'PY'
from pathlib import Path
import re

path = Path("Cargo.toml")
text = path.read_text()
original = text

# Remove forwarded bundled features anywhere in root feature lists.
text = re.sub(r'(["\'])opus2/bundled\1\s*,?', '', text)
text = re.sub(r'(["\'])libopus_sys/bundled\1\s*,?', '', text)

lines = text.splitlines()
out = []
in_opus_section = False

for line in lines:
    stripped = line.strip()

    if stripped.startswith("[") and stripped.endswith("]"):
        in_opus_section = stripped in {
            "[dependencies.opus2]",
            "[dependencies.libopus_sys]",
        }

    inline_opus = re.match(r"^\s*(opus2|libopus_sys)\s*=", line) is not None

    if in_opus_section or inline_opus:
        line = re.sub(r'(["\'])bundled\1\s*,?', '', line)
        line = re.sub(r",\s*]", "]", line)
        line = re.sub(r"\[\s*,", "[", line)

    out.append(line)

updated = "\n".join(out)
if text.endswith("\n"):
    updated += "\n"

path.write_text(updated)

if updated != original:
    print("Removed bundled Opus feature configuration.")
else:
    print("No explicit bundled Opus feature was present.")
PY

if ! cargo +"$TOOLCHAIN" metadata --no-deps --format-version 1 >/dev/null; then
    echo "Cargo.toml edit was invalid; restoring backup."
    mv Cargo.toml.before-mac-fix Cargo.toml
    exit 1
fi

echo "[6/8] Verifying native Homebrew Opus..."
OPUS_PREFIX="$("$BREW" --prefix opus)"
OPUS_STATIC="$OPUS_PREFIX/lib/libopus.a"

if [[ ! -f "$OPUS_STATIC" ]]; then
    echo "ERROR: $OPUS_STATIC not found"
    exit 1
fi

OPUS_INFO="$(file "$OPUS_STATIC")"
echo "$OPUS_INFO"

if [[ "$OPUS_INFO" != *"arm64"* && "$OPUS_INFO" != *"universal binary"* ]]; then
    echo "Reinstalling Opus natively for ARM64..."
    arch -arm64 "$BREW" reinstall opus
fi

echo "[7/8] Removing broken Intel artifacts..."
cargo +"$TOOLCHAIN" clean || true
rm -rf target
rm -rf .rust-analyzer-target

echo "[8/8] Rebuilding Lily against native macOS Opus..."
env \
    -u OPUS_BUNDLED \
    -u LIBOPUS_BUNDLED \
    -u OPUS_STATIC \
    -u LIBOPUS_STATIC \
    PATH="/opt/homebrew/bin:/opt/homebrew/sbin:$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
    OPUS_LIB_DIR="$OPUS_PREFIX" \
    LIBOPUS_LIB_DIR="$OPUS_PREFIX" \
    OPUS_NO_PKG=1 \
    LIBOPUS_NO_PKG=1 \
    CC="/usr/bin/clang" \
    CXX="/usr/bin/clang++" \
    MACOSX_DEPLOYMENT_TARGET="11.0" \
    CMAKE_OSX_ARCHITECTURES="arm64" \
    cargo +"$TOOLCHAIN" build --target "$TARGET"

echo "============================================================"
echo " Mac ARM64 repair completed successfully."
echo "============================================================"
echo "Starting Lily..."

exec env \
    -u OPUS_BUNDLED \
    -u LIBOPUS_BUNDLED \
    -u OPUS_STATIC \
    -u LIBOPUS_STATIC \
    PATH="/opt/homebrew/bin:/opt/homebrew/sbin:$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
    OPUS_LIB_DIR="$OPUS_PREFIX" \
    LIBOPUS_LIB_DIR="$OPUS_PREFIX" \
    OPUS_NO_PKG=1 \
    LIBOPUS_NO_PKG=1 \
    cargo +"$TOOLCHAIN" run --target "$TARGET"

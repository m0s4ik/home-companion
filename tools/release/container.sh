#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# The release bundle, built whole from this checkout in a throwaway Debian 13 arm64 container, as root: the
# programs, UxPlay and the web helper are compiled here, natively; the rest comes from fetch-parts.sh. This is what
# the release workflow runs (.github/workflows/release.yml), and it works on any arm64 machine with Docker:
#
#   docker run --rm -v "$PWD:/src" debian:13 /src/tools/release/container.sh <version>     # -> out/release/
#
# In steps, as the workflow does to build the programs on three machines at once:
#
#   container.sh <version> software|gpu|helpers     # some of the programs -> out/programs/
#   container.sh <version> pack                     # the rest, and the bundle with the programs of out/programs/
#
# target/ and out/ are root's afterwards.
set -eu

VERSION=${1:?usage: container.sh <version> [software|gpu|helpers|pack]}
STEP=${2:-all}
case "$STEP" in all | software | gpu | helpers | pack) ;; *) echo "no step \"$STEP\"" >&2; exit 2 ;; esac
SRC=$(cd "$(dirname "$0")/../.." && pwd)
[ "$(id -u)" = 0 ] || { echo "run it as root in a container" >&2; exit 2; }
{ [ -e /.dockerenv ] || [ -e /run/.containerenv ]; } || { echo "only in a container: it changes the system" >&2; exit 2; }
[ "$(dpkg --print-architecture)" = arm64 ] || { echo "an arm64 container is needed" >&2; exit 2; }
PARTS=$(mktemp -d)
cd "$SRC"

echo "== packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -q >/dev/null
# The programs, then UxPlay (tools/airplay/build-uxplay.sh), then the web helper (web/home-companion-web)
apt-get install -y -q --no-install-recommends ca-certificates curl git unzip file python3 build-essential cmake pkg-config \
    libasound2-dev libudev-dev libinput-dev libxkbcommon-dev libgbm-dev libegl-dev libgles-dev libdrm-dev \
    libfontconfig-dev libfreetype-dev \
    libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libplist-dev libssl-dev libavahi-compat-libdnssd-dev \
    libpng-dev libglib2.0-dev libsoup-3.0-dev libwpe-1.0-dev >/dev/null
git config --global --add safe.directory "$SRC"

echo "== parts"
case "$STEP" in
all | pack)
    tools/release/fetch-parts.sh "$PARTS" mdi wpe wpe-dev
    apt-get install -y -q --no-install-recommends "$PARTS/libwpewebkit.deb" >/dev/null
    # Unpacked, not installed: it asks for Debian's own build of the library, and ours has another revision
    dpkg -x "$PARTS/libwpewebkit-dev.deb" /
    ;;
esac
case "$STEP" in all | software | gpu) crates/wakeword/tools/fetch-tflm.sh ;; esac

echo "== Rust (stable, as in the CI)"
RUSTUP=1.29.4
RUSTUP_SHA=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125
curl -fsSL --retry 6 --retry-all-errors -o "$PARTS/rustup-init" \
    "https://static.rust-lang.org/rustup/archive/$RUSTUP/aarch64-unknown-linux-gnu/rustup-init"
echo "$RUSTUP_SHA  $PARTS/rustup-init" | sha256sum -c --status || { echo "rustup-init: another sha256" >&2; exit 1; }
chmod +x "$PARTS/rustup-init"
"$PARTS/rustup-init" -q -y --profile minimal --default-toolchain stable --no-modify-path
"$HOME/.cargo/bin/rustc" -V

JOBS=$(nproc)
export JOBS
case "$STEP" in
software | gpu | helpers)
    ONLY=$STEP tools/release/build-bundle.sh "$VERSION"
    exit 0
    ;;
pack) export PROGRAMS="$SRC/out/programs" ;;
esac
MDI_JS=$PARTS/mdi.js tools/release/build-bundle.sh "$VERSION"
cat "out/release/home-companion-$VERSION-arm64/VERSION"

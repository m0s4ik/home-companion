#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Builds the release bundle home-companion-<version>-arm64.tar.gz: the binaries cross-built for arm64 and
# stripped, the character, the locales, the systemd units, the firewall and udev files, install.sh and the
# licences, in one tree that install.sh installs on the device (packaging/README.md), and the release's
# SHA256SUMS next to it. One bundle for both devices: the body is built twice, opt/home-companion with the GPU
# (ThinkSmart View) and opt/home-companion-software without (Echo Show 5: no libgbm.so.1 there, and the other
# does not start without it); install.sh takes the device's one.
#
#   tools/release/build-bundle.sh <version> [out-dir]        # out-dir defaults to out/release
# <version> is the one of crates/home-companion/Cargo.toml.
#
# The release workflow (.github/workflows/release.yml) runs it through container.sh, in a Debian 13 arm64 container
# where every part is built or fetched. It also runs on amd64 Debian 13 with the arm64 multiarch libraries, Rust's aarch64-unknown-linux-gnu target and
# aarch64-linux-gnu-gcc, like the device builds, and npm (Debian's package npm) unless MDI_JS is set. Environment:
#   WEB_HELPER=<file>  the web helper home-companion-web (web/, C) already built for arm64: it needs
#                      libwpewebkit-2.0-dev 2.54, which an amd64 cross setup does not have; built here with
#                      `make -C web/home-companion-web` when its pkg-config file is found
#   UXPLAY=<file>      UxPlay already built by tools/airplay/build-uxplay.sh with the patch of this commit (else it is
#                      built now)
#   MDI_JS=<file>      @mdi/js 7.4.47's mdi.js, for the board's icons (opt/icons/mdi.json, made by
#                      tools/make-board-icons.py); without it npm is needed: `npm pack @mdi/js@7.4.47` fetches it
#   JOBS=<n>           cargo's jobs (default 6)
#   ONLY=<part>        builds only a part of the programs, into out-dir (default out/programs): software (the body
#                      without the GPU), gpu (the other one) or helpers (brain, panel, reflex)
#   PROGRAMS=<dir>     the programs of the three parts, built with ONLY from this commit and with this rustc: taken
#                      from there. The release workflow builds the parts at the same time, each on its own machine
# The Vosk language models are not in the bundle (~50-90 MB each): install.sh downloads them.
set -eu
umask 022 # the bundle's permissions, whoever builds it

VERSION=${1:?usage: build-bundle.sh <version> [out-dir]}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
ONLY=${ONLY:-}
case "$ONLY" in
'') DIR=${2:-$ROOT/out/release} ;;
software | gpu | helpers) DIR=${2:-$ROOT/out/programs} ;;
*) echo "ONLY: software, gpu or helpers" >&2; exit 2 ;;
esac
OUT=$(mkdir -p "$DIR" && cd "$DIR" && pwd)
NAME=home-companion-$VERSION-arm64
STAGE=$OUT/$NAME
TARGET=aarch64-unknown-linux-gnu
REL=$ROOT/target/$TARGET/release
STRIP=aarch64-linux-gnu-strip

case "$VERSION" in *[!0-9A-Za-z.~+-]*) echo "version: letters, digits and . ~ + - only" >&2; exit 2 ;; esac
cd "$ROOT"
# The programs say Cargo.toml's version, the bundle's name and VERSION this one: the same
CRATE=$(sed -n 's/^version *= *"\(.*\)"/\1/p' crates/home-companion/Cargo.toml | head -n 1)
[ "$VERSION" = "$CRATE" ] || { echo "version $VERSION, but crates/home-companion/Cargo.toml says $CRATE" >&2; exit 2; }
# The board's icons need one of the two: checked now, not after the long builds.
check_mdi() {
    head -n 1 "$1" | grep -q 'Material Design Icons v7.4.47' || { echo "$1: not @mdi/js 7.4.47" >&2; exit 1; }
}
if [ -n "$ONLY" ]; then
    : # no icons in the programs
elif [ -n "${MDI_JS:-}" ]; then
    { [ -f "$MDI_JS" ] && [ -r "$MDI_JS" ]; } || { echo "MDI_JS=$MDI_JS: not a readable file" >&2; exit 1; }
    check_mdi "$MDI_JS"
elif ! command -v npm >/dev/null 2>&1; then
    echo "npm is needed for the board's icons and was not found: install it (Debian: apt install npm)," >&2
    echo "or set MDI_JS=<mdi.js of @mdi/js 7.4.47>" >&2
    exit 1
fi
COMMIT=$(git rev-parse --short HEAD)
DIRTY=
if git status --porcelain --untracked-files=no | grep -q .; then DIRTY=+dirty; fi

export PATH="$HOME/.cargo/bin:$PATH" CARGO_BUILD_JOBS="${JOBS:-6}"
export PKG_CONFIG_SYSROOT_DIR=/ PKG_CONFIG_PATH=/usr/lib/aarch64-linux-gnu/pkgconfig PKG_CONFIG_ALLOW_CROSS=1

VOSK=crates/reflex/third_party/vosk/aarch64/libvosk.so
# build PART DIR: the part's programs, stripped, in DIR
build() {
    case "$1" in
    software)
        cargo build -q --release --target $TARGET -p home-companion --no-default-features --features fbdev
        $STRIP -o "$2/home-companion-software" "$REL/home-companion"
        ;;
    gpu)
        cargo build -q --release --target $TARGET -p home-companion --no-default-features --features fbdev,gpu
        $STRIP -o "$2/home-companion" "$REL/home-companion"
        ;;
    helpers)
        cargo build -q --release --target $TARGET -p brain
        cargo build -q --release --target $TARGET -p panel
        cargo build -q --release --target $TARGET -p reflex --features vosk --bin home-companion-reflex
        for b in home-companion-brain home-companion-panel home-companion-reflex; do
            $STRIP -o "$2/$b" "$REL/$b"
        done
        ;;
    esac
    git checkout -q Cargo.lock 2>/dev/null || true
}
# What a part was built from: the three and the bundle must say the same
from() { echo "home-companion $VERSION, commit $COMMIT$DIRTY, $(rustc -V)"; }

case "$ONLY" in
'' | helpers) [ -f "$VOSK" ] || crates/reflex/tools/fetch-vosk.sh ;;
esac
if [ -n "$ONLY" ]; then
    echo "== $ONLY ($TARGET)"
    rm -f "$OUT/$ONLY.from"
    build "$ONLY" "$OUT"
    from >"$OUT/$ONLY.from"
    ls -l "$OUT"
    exit 0
fi

rm -rf "$STAGE" "$OUT/$NAME.tar.gz" "$OUT/SHA256SUMS"
echo "== the crates in the programs"
# For THIRD-PARTY.md, before anything else: with PROGRAMS nothing has fetched the crates yet, and a network that fails
# must stop the build, not shorten the list
cargo fetch -q --locked --target $TARGET
CRATES=$(mktemp)
trap 'rm -f "$CRATES"' EXIT
for spec in "home-companion --no-default-features --features fbdev,gpu" "brain" "panel" "reflex --features vosk"; do
    # shellcheck disable=SC2086
    cargo tree -q --locked -p $spec --target $TARGET -e normal --prefix none -f '{p}|{l}' >>"$CRATES"
done
[ -s "$CRATES" ] || { echo "cargo tree: no crates" >&2; exit 1; }

echo "== binaries ($TARGET)"
mkdir -p "$STAGE/opt/lib" "$STAGE/opt/airplay" "$STAGE/packaging" "$STAGE/tools" "$STAGE/licenses" "$STAGE/source"
if [ -n "${PROGRAMS:-}" ]; then
    for part in software gpu helpers; do
        [ "$(cat "$PROGRAMS/$part.from")" = "$(from)" ] ||
            { echo "$PROGRAMS: $part is from \"$(cat "$PROGRAMS/$part.from")\", not from \"$(from)\"" >&2; exit 1; }
    done
    for b in home-companion home-companion-software home-companion-brain home-companion-reflex home-companion-panel; do
        install -m 0755 "$PROGRAMS/$b" "$STAGE/opt/$b"
    done
else
    # The two bodies have the same path in target/: the first is taken before the second is built
    for part in software gpu helpers; do build "$part" "$STAGE/opt"; done
fi
install -m 0755 "$VOSK" "$STAGE/opt/lib/libvosk.so"
# The libraries the two bodies ask for (the same check as in .github/workflows/ci.yml): a new one would stop
# the program before it starts on a device that does not have it
check_needed() {
    needed=$(aarch64-linux-gnu-readelf -d "$1" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
    [ -n "$needed" ] || { echo "$1: no NEEDED libraries read" >&2; exit 1; }
    for l in $needed; do
        case " $2 " in *" $l "*) ;; *) echo "unexpected NEEDED $l in $1" >&2; exit 1 ;; esac
    done
}
BASE_LIBS="libasound.so.2 libstdc++.so.6 libgcc_s.so.1 libm.so.6 libc.so.6 ld-linux-aarch64.so.1"
check_needed "$STAGE/opt/home-companion-software" "$BASE_LIBS"
check_needed "$STAGE/opt/home-companion" "$BASE_LIBS libgbm.so.1"
# and the ThinkSmart View's really draws with the GPU: without it, it would fall back to software and only log it
echo "$needed" | grep -qxF libgbm.so.1 || { echo "opt/home-companion does not ask for libgbm.so.1: built without the GPU" >&2; exit 1; }

echo "== web helper"
if [ -n "${WEB_HELPER:-}" ]; then
    install -m 0755 "$WEB_HELPER" "$STAGE/opt/home-companion-web"
    WEB_FROM="prebuilt ($(basename "$WEB_HELPER"), sha256 $(sha256sum "$WEB_HELPER" | cut -c1-16))"
elif PKG_CONFIG_LIBDIR=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig pkg-config --exists wpe-webkit-2.0; then
    make -C web/home-companion-web CC=aarch64-linux-gnu-gcc \
        PKG_CONFIG="env PKG_CONFIG_LIBDIR=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig pkg-config" >/dev/null
    $STRIP -o "$STAGE/opt/home-companion-web" web/home-companion-web/home-companion-web
    WEB_FROM="built from web/home-companion-web"
else
    echo "no libwpewebkit-2.0-dev for arm64 here: set WEB_HELPER=<prebuilt home-companion-web>" >&2
    exit 1
fi
file "$STAGE/opt/home-companion-web" | grep -q 'ARM aarch64' || { echo "$WEB_HELPER: not an arm64 binary" >&2; exit 1; }

echo "== UxPlay"
if [ -n "${UXPLAY:-}" ]; then
    install -m 0755 "$UXPLAY" "$STAGE/opt/airplay/uxplay"
else
    tools/airplay/build-uxplay.sh "$OUT/uxplay" >/dev/null
    install -m 0755 "$OUT/uxplay/uxplay" "$STAGE/opt/airplay/uxplay"
fi
file "$STAGE/opt/airplay/uxplay" | grep -q 'ARM aarch64' || { echo "uxplay: not an arm64 binary" >&2; exit 1; }
# One built before the patch had the music alone would end at once on the Echo Show 5, which has no video plugins
grep -aqF 'home-companion: music only' "$STAGE/opt/airplay/uxplay" ||
    { echo "uxplay: built with an older patch: build it again with tools/airplay/build-uxplay.sh" >&2; exit 1; }

echo "== data, packaging, docs"
cp -R characters "$STAGE/opt/characters"
cp -R locales "$STAGE/opt/locales"
# The background sounds (sounds/ambient, credits in its CREDITS.md): beside the locales, as the body
# looks for them.
cp -R sounds "$STAGE/opt/sounds"
# The Japanese signs of the screen (tools/make-font-ja.sh): install.sh shows them to fontconfig.
cp -R fonts "$STAGE/opt/fonts"
# The board's icons (every MDI icon as path data, read by the body only for a tile's icon that is
# not built in): beside the locales, as the body looks for them.
if [ -z "${MDI_JS:-}" ]; then
    rm -rf "$OUT/mdi" && mkdir -p "$OUT/mdi"
    (cd "$OUT/mdi" && npm pack -q @mdi/js@7.4.47 >/dev/null && tar -xzf mdi-js-7.4.47.tgz)
    MDI_JS=$OUT/mdi/package/mdi.js
    check_mdi "$MDI_JS"
fi
python3 -I tools/make-board-icons.py "$MDI_JS" --json "$STAGE/opt/icons/mdi.json" >/dev/null
cp packaging/home-companion.service packaging/home-companion-brain.service packaging/home-companion-web.service \
    packaging/home-companion.nft packaging/99-home-companion-backlight.rules \
    packaging/home-companion-update.sh packaging/home-companion-update.service packaging/home-companion-update.path \
    packaging/home-companion-audio-reboot.sh \
    packaging/home-companion-panel.socket packaging/home-companion-panel.service \
    packaging/home-companion.toml.in packaging/brain.toml.in \
    packaging/echo-show-5.toml packaging/echo-show-5.service.conf "$STAGE/packaging/"
install -m 0755 packaging/install.sh "$STAGE/install.sh"
install -m 0755 tools/slim-vosk-model.py "$STAGE/tools/"
cp packaging/INSTALL.md "$STAGE/INSTALL.md"
cp LICENSE "$STAGE/LICENSE"
# What the binaries contain or the bundle carries, and under which licence
cp /usr/share/common-licenses/Apache-2.0 "$STAGE/licenses/Apache-2.0.txt"
cp third_party/femtovg/LICENSE-MIT "$STAGE/licenses/femtovg-LICENSE-MIT"
cp crates/wakeword/THIRD_PARTY.md "$STAGE/licenses/wakeword-THIRD_PARTY.md"
cp crates/panel/web/vendor/LICENSE "$STAGE/licenses/gridstack-LICENSE"
cp third_party/femtovg/femtovg-0.27.0-rotation.patch "$STAGE/source/" 2>/dev/null || cp third_party/femtovg-0.27.0-rotation.patch "$STAGE/source/"
cp third_party/i-slint-core-1.18.1-text-redraw.patch "$STAGE/source/"
cp tools/airplay/uxplay-1.73.7-home-companion.patch tools/airplay/build-uxplay.sh "$STAGE/source/"
{
    echo "# Third-party software in home-companion $VERSION"
    echo
    echo "home-companion itself is GPL-3.0-or-later (LICENSE); the character Alfred is CC0-1.0 (opt/characters/alfred),"
    echo "except the wake and stop word models, whose licences are next to them (opt/characters/alfred/wakeword/LICENSE,"
    echo "opt/characters/alfred/stopword/LICENSE-stop and README.md: \"basta\" and \"stop_alfred\" were trained with"
    echo "synthetic voices that include Piper voices under non-commercial licences)."
    echo
    echo "- opt/lib/libvosk.so: Vosk API 0.3.45 (Alpha Cephei), Apache-2.0 (licenses/Apache-2.0.txt), unmodified"
    echo "  official build. The language models install.sh downloads (vosk-model-small-*) are Apache-2.0 too."
    echo "- opt/airplay/uxplay: UxPlay 1.73.7 (https://github.com/FDH2/UxPlay, tag v1.73.7), GPL-3.0 (LICENSE), with"
    echo "  source/uxplay-1.73.7-home-companion.patch, built by source/build-uxplay.sh."
    echo "- TensorFlow Lite Micro, microfrontend, FlatBuffers (Apache-2.0) and KISS FFT (BSD-3-Clause) in
  opt/home-companion and opt/home-companion-software (the wake word): licenses/wakeword-THIRD_PARTY.md.
- femtovg 0.27.0 (in opt/home-companion, not in opt/home-companion-software): MIT OR Apache-2.0, with source/femtovg-0.27.0-rotation.patch."
    echo "- Slint 1.18.1 (in both bodies): GPL-3.0 (LICENSE), its i-slint-core with"
    echo "  source/i-slint-core-1.18.1-text-redraw.patch."
    echo "- opt/sounds/ambient: ten recordings from Blanket's sounds (freesound.org, soundbible.com): CC0-1.0,"
    echo "  public domain, CC-BY-4.0 and CC-BY-3.0, each one's author, source and changes in"
    echo "  opt/sounds/ambient/CREDITS.md (mono, 48 kHz, levelled, re-encoded)."
    echo "- opt/fonts: Noto Sans JP 2.004 (https://github.com/notofonts/noto-cjk), SIL Open Font License 1.1"
    echo "  (opt/fonts/NotoSansJP-LICENSE.txt), only the signs Japanese normally uses."
    echo "- opt/icons/mdi.json and the board's built-in icons in both bodies: Material Design Icons 7.4.47"
    echo "  (Pictogrammers, https://pictogrammers.com/library/mdi/), path data from @mdi/js, Apache-2.0"
    echo "  (licenses/Apache-2.0.txt); the screen's other icons are the same set."
    echo "- gridstack.js 14.1.0 (https://gridstackjs.com/, in opt/home-companion-panel: the browser panel's board"
    echo "  editor), MIT (licenses/gridstack-LICENSE), unmodified (crates/panel/web/vendor/README.md: the hashes)."
    echo "- opt/home-companion-web links the system's WPE WebKit (LGPL-2.1/BSD) dynamically; nothing of it is in the bundle."
    echo
    echo "## Rust crates compiled into the binaries (name version | licence)"
    echo
    sed -e 's/ (\*)$//' -e 's/ (\/[^)]*)//' -e 's/ (proc-macro)//' "$CRATES" | sort -u | sed 's/^/- /'
} >"$STAGE/THIRD-PARTY.md"
printf 'version=%s\ncommit=%s%s\nbuilt=%s\nweb_helper=%s\n' "$VERSION" "$COMMIT" "$DIRTY" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    "$WEB_FROM" | sed "s|$ROOT/||; s|$HOME|~|" >"$STAGE/VERSION"

# Nothing private in the bundle's text files (the whole private range 192.168.0.0/16, as in the panel's (check-private: allow)
# IPAddressAllow, is not an address)
if grep -rIn -E '192\.168\.|10\.100\.' "$STAGE" | grep -v -E '192\.168\.0\.0/16' | grep -q .; then
    echo "private-looking addresses in:" >&2
    grep -rIn -E '192\.168\.|10\.100\.' "$STAGE" | grep -v -E '192\.168\.0\.0/16' >&2
    exit 1
fi

(cd "$STAGE" && find . -type f -print | LC_ALL=C sort | xargs sha256sum >"$OUT/SHA256SUMS.tmp")
mv "$OUT/SHA256SUMS.tmp" "$STAGE/SHA256SUMS"
tar -C "$OUT" --owner=0 --group=0 --numeric-owner --sort=name -czf "$OUT/$NAME.tar.gz" "$NAME"
# The release's SHA256SUMS (the updater, get.sh and thinksmart-app-install read it): published beside the bundle
(cd "$OUT" && sha256sum "$NAME.tar.gz" >SHA256SUMS && cat SHA256SUMS)
ls -l "$OUT/$NAME.tar.gz"
du -sh "$STAGE"

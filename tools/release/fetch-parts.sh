#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# The parts of a release that this repository does not build, each from its public place and with its SHA-256
# fixed here. Used by container.sh and check-bundle.sh; it runs anywhere with curl.
#
#   tools/release/fetch-parts.sh <dir> <part>...        # -> <dir>/<file>, the names below
#
#   mdi       mdi.js of @mdi/js 7.4.47 (npm): the board's icons (MDI_JS of build-bundle.sh)
#   wpe       WPE WebKit 2.54.2 for Debian 13, the package the ThinkSmart View's system has: the release
#             wpe-2.54.2 of thinksmart-view-debian, which says how it is built (image/build-wpe.sh)
#   wpe-dev   its headers: Debian's own package of the same version, unchanged, from snapshot.debian.org
#
# For another version: change the address and the sum together. The two wpe parts go together, and the web helper
# runs on their version or a later one.
set -eu

DIR=${1:?usage: fetch-parts.sh <dir> <part>...}
shift
mkdir -p "$DIR"

# get FILE SHA256 URL
get() {
    if ! echo "$2  $DIR/$1" | sha256sum -c --status 2>/dev/null; then
        curl -fsSL --retry 6 --retry-all-errors --retry-delay 5 --connect-timeout 30 -o "$DIR/$1.part" "$3"
        echo "$2  $DIR/$1.part" | sha256sum -c --status ||
            { echo "$3: sha256 $(sha256sum "$DIR/$1.part" | cut -d' ' -f1), expected $2" >&2; exit 1; }
        mv "$DIR/$1.part" "$DIR/$1"
    fi
    echo "$2  $1"
}

for part; do
    case "$part" in
    mdi)
        get mdi-js.tgz 83c7da0af018050b208e61629bbfb549bfad2eed57482e0923eff2eeaeb12d93 \
            https://registry.npmjs.org/@mdi/js/-/js-7.4.47.tgz
        tar -xzOf "$DIR/mdi-js.tgz" package/mdi.js >"$DIR/mdi.js"
        ;;
    wpe)
        get libwpewebkit.deb c4285473e5cfcba700f09abdcc7706b9832fde1f770123e8c3ed0560a65f4ca7 \
            https://github.com/m0s4ik/thinksmart-view-debian/releases/download/wpe-2.54.2/libwpewebkit-2.0-1_2.54.2-1.bpo13.1_arm64.deb
        ;;
    wpe-dev)
        get libwpewebkit-dev.deb 4e874959622f4ae3115830ba0749ab8a7f5a42168a938648d434ee791ba2ca71 \
            https://snapshot.debian.org/file/fadd739998869fb493a35f32cad38208a33974f4
        ;;
    *) echo "unknown part: $part" >&2; exit 2 ;;
    esac
done

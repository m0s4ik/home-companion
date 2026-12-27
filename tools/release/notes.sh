#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# The skeleton of a release's notes, on standard output, for the draft the release workflow makes: the same parts as the
# releases before, to be written by hand before publishing ("TODO" marks each).
#
#   tools/release/notes.sh <version>        # needs the repository's tags
set -eu

VERSION=${1:?usage: notes.sh <version>}
REPO=https://github.com/m0s4ik/home-companion
cd "$(dirname "$0")/../.."
# The release before: a release candidate comes before its release; a release is told from the release before it
tags() { git tag -l 'v[0-9]*' | case "$VERSION" in *-rc*) cat ;; *) grep -v -e -rc || true ;; esac; }
PREVIOUS=$({ tags; echo "v$VERSION"; } | sort -u | sed 's/-rc/~rc/' | sort -V | sed 's/~rc/-rc/' |
    awk -v v="v$VERSION" '$0 == v { print p; exit } { p = $0 }')

echo "TODO: what this release is, in two sentences."
if [ -n "$PREVIOUS" ]; then
    echo "Changes since [${PREVIOUS#v}]($REPO/releases/tag/$PREVIOUS)."
fi
cat <<END

## New

- TODO

## Changed

- TODO

## Fixed

- TODO

## Known

- TODO

## Install

On a ThinkSmart View with [thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian) or an Echo Show 5 with [echo-show-debian](https://github.com/m0s4ik/echo-show-debian), on the device:

\`\`\`sh
END
case "$VERSION" in
*-rc*)
    cat <<END
curl -fsSL https://raw.githubusercontent.com/m0s4ik/home-companion/v$VERSION/packaging/get.sh | sh -s -- --release v$VERSION
\`\`\`

or from the phone, in the system's Wi-Fi setup: tick home-companion and, under *advanced*, *also offer release candidates*. On a device that already has home-companion: *More → Settings → Information → Updates*, with *Release candidates too* on.
END
    ;;
*)
    cat <<END
curl -fsSL https://raw.githubusercontent.com/m0s4ik/home-companion/main/packaging/get.sh | sh
\`\`\`

or from the phone, in the system's Wi-Fi setup: tick home-companion. On a device that already has home-companion: *More → Settings → Information → Updates*.
END
    ;;
esac

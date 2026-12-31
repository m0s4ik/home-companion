#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Our Sendspin player in front of the server library of Music Assistant 2.11, in strict mode, where
# any deviation closes the connection. By hand, not in the CI: it downloads the library from PyPI
# (exact versions and hashes, ready-made wheels only) into a directory that is thrown away.
#
# The test itself runs in a network namespace that has only the loopback, so nothing it does can
# reach a real Music Assistant or announce itself on the network.
#
#   tools/sendspin/against-aiosendspin.sh            all of it, about a minute
#   AIOSENDSPIN_VENV=<dir> …                         a venv made before, not thrown away
set -eu
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' INT TERM

venv=${AIOSENDSPIN_VENV:-$work/venv}
if [ ! -x "$venv/bin/python" ]; then
    python3 -m venv "$venv"
    "$venv/bin/pip" install --quiet --disable-pip-version-check --only-binary :all: --require-hashes --no-deps \
        -r tools/sendspin/requirements.txt
fi
cargo build --quiet -p sendspin --example log-player
player=${CARGO_TARGET_DIR:-target}/debug/examples/log-player

unshare --user --net --map-root-user sh -c 'ip link set lo up && exec "$@"' sh \
    "$venv/bin/python" -I tools/sendspin/against_aiosendspin.py "$player" "$work"

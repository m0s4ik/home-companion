#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Checks a finished bundle, as it is published: the sums, the version and the commit it says, what is in it, and that every
# program starts on a plain Debian 13. In a throwaway arm64 container, as root, with the two files of the release:
#
#   docker run --rm -v "$PWD:/src:ro" -v <dir>:/release:ro debian:13 \
#       /src/tools/release/check-bundle.sh /release <version> [commit]
#
# How it installs is packaging/tests/install.sh's work, with the same bundle.
set -eu

DIR=${1:?usage: check-bundle.sh <dir> <version> [commit]}
VERSION=${2:?usage: check-bundle.sh <dir> <version> [commit]}
COMMIT=${3:-}
HERE=$(cd "$(dirname "$0")" && pwd)
[ "$(id -u)" = 0 ] || { echo "run it as root in a container" >&2; exit 2; }
{ [ -e /.dockerenv ] || [ -e /run/.containerenv ]; } || { echo "only in a container: it changes the system" >&2; exit 2; }
[ "$(dpkg --print-architecture)" = arm64 ] || { echo "an arm64 container is needed" >&2; exit 2; }
NAME=home-companion-$VERSION-arm64
T=$(mktemp -d)
B=$T/$NAME
die() { echo "FAIL  $1" >&2; exit 1; }
ok() { echo "ok    $1"; }

[ "$(ls "$DIR")" = "$(printf 'SHA256SUMS\n%s.tar.gz' "$NAME")" ] || die "not the two files of a release: $(ls "$DIR")"
[ "$(cut -d' ' -f3- "$DIR/SHA256SUMS")" = "$NAME.tar.gz" ] || die "SHA256SUMS is not of $NAME.tar.gz alone"
(cd "$DIR" && sha256sum -c --quiet SHA256SUMS) || die "SHA256SUMS"
ok "SHA256SUMS"

tar -tvzf "$DIR/$NAME.tar.gz" --numeric-owner >"$T/list"
awk -v n="$NAME/" '$2 != "0/0" || index($6, n) != 1 || $1 !~ /^[-d]/ { bad = 1; print } END { exit bad }' "$T/list" ||
    die "an owner other than root, a path outside $NAME/, or not a plain file"
awk '$1 ~ /^.....w/ || $1 ~ /^........w/ { bad = 1; print } END { exit bad }' "$T/list" || die "writable by others than root"
ok "owners and permissions"

tar -C "$T" -xzf "$DIR/$NAME.tar.gz"
(cd "$B" && sha256sum -c --quiet SHA256SUMS) || die "the bundle's own SHA256SUMS"
(cd "$B" && find . -type f ! -path ./SHA256SUMS | LC_ALL=C sort) >"$T/files"
sed 's/^[0-9a-f]*  //' "$B/SHA256SUMS" | LC_ALL=C sort | cmp -s - "$T/files" || die "files that its SHA256SUMS does not have"
ok "the bundle's own SHA256SUMS ($(wc -l <"$T/files") files)"

grep -qx "version=$VERSION" "$B/VERSION" || die "VERSION: $(cat "$B/VERSION")"
C=$(sed -n 's/^commit=//p' "$B/VERSION")
case "$C" in '' | *+dirty) die "commit \"$C\": not built from a clean checkout" ;; esac
[ -z "$COMMIT" ] || case "$COMMIT" in "$C"*) ;; *) die "built from $C, not from $COMMIT" ;; esac
ok "version $VERSION, commit $C"

# The licences of what the programs contain: each program, and every crate whose files one of them names
grep -aohE 'registry/src/[^/]+/[A-Za-z0-9_-]+-[0-9]+\.[0-9]+\.[0-9]+[^/]*/' "$B"/opt/home-companion* | cut -d/ -f4 |
    sed 's/-\([0-9]*\.[0-9]*\.[0-9].*\)$/ v\1/' | sort -u >"$T/crates"
[ -s "$T/crates" ] || die "no crate read in the programs"
for c in home-companion brain panel reflex; do echo "$c v$VERSION"; done >>"$T/crates"
sed -n 's/^- \([^ |]* v[^ |]*\)|..*/\1/p' "$B/THIRD-PARTY.md" | LC_ALL=C sort -u >"$T/listed"
LC_ALL=C sort -u "$T/crates" | LC_ALL=C comm -23 - "$T/listed" >"$T/missing"
[ ! -s "$T/missing" ] || die "not in THIRD-PARTY.md, or without a licence: $(tr '\n' ',' <"$T/missing")"
ok "THIRD-PARTY.md ($(wc -l <"$T/listed") crates)"

echo "== packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -q >/dev/null
apt-get install -y -q --no-install-recommends ca-certificates curl libasound2t64 libstdc++6 libgcc-s1 libatomic1 >/dev/null 2>&1
# starts PROGRAM WANTED-CODE WANTED-TEXT ARGUMENTS...: runs it, no longer than some seconds
starts() {
    p=$1 want=$2 text=$3
    shift 3
    code=0
    timeout 20 "$B/opt/$p" "$@" >"$T/out" 2>&1 </dev/null || code=$?
    { [ "$code" = "$want" ] && grep -qF -- "$text" "$T/out"; } || { cat "$T/out" >&2; die "$p $*: exit $code"; }
    ok "$p: $(grep -F -m 1 -- "$text" "$T/out")"
}
# As on the Echo Show 5: no libgbm
starts home-companion-software 0 "$VERSION" --version
! "$B/opt/home-companion" --version >/dev/null 2>&1 || die "opt/home-companion starts without libgbm.so.1: is it the one with the GPU?"
starts home-companion-brain 0 "$VERSION" --version
starts home-companion-panel 1 "usage: home-companion-panel" --help
starts home-companion-reflex 64 "usage: home-companion-reflex" --help
"$HERE/fetch-parts.sh" "$T/parts" wpe >/dev/null
apt-get install -y -q --no-install-recommends "$T/parts/libwpewebkit.deb" libgbm1 libegl1 libgles2 libpng16-16t64 libgstreamer1.0-0 \
    libgstreamer-plugins-base1.0-0 libplist-2.0-4 libavahi-compat-libdnssd1 libssl3t64 >/dev/null 2>&1
starts home-companion 0 "$VERSION" --version
starts home-companion-web 0 "--token-stdin" --help
starts airplay/uxplay 0 "1.73" -v
echo "all passed"

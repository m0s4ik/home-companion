#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Installs or upgrades home-companion on the device it runs on, in one command: a ThinkSmart View with
# thinksmart-view-debian or an Echo Show 5 (1st generation) with echo-show-debian. On the device:
#
#   curl -fsSL https://raw.githubusercontent.com/m0s4ik/home-companion/main/packaging/get.sh | sh
#   ... | sh -s -- --release v0.6.0-rc4        # that release instead of the latest (release candidates too)
#   ... | sh -s -- --language it               # every other option goes to install.sh (packaging/README.md)
#   ... | sh -s -- --uninstall [--purge]       # like /opt/home-companion/install.sh, which downloads nothing
#
# It downloads the release's bundle, checks it against the release's SHA256SUMS and runs its
# install.sh --yes, which knows the device, stops on any other and keeps an existing configuration.
# An installed version newer than the latest release (a release candidate) stays: only --release goes back.
set -eu

REPO=m0s4ik/home-companion

die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

# newer A B: version A comes after B (0.6.0-rc2 before 0.6.0, as ~ says to dpkg and - does not)
newer() { dpkg --compare-versions "$(echo "$1" | sed 's/-/~/')" gt "$(echo "$2" | sed 's/-/~/')"; }

# In a function, called on the last line: a download cut in half runs nothing.
main() {
    TAG='' REMOVE=''
    # What is not ours stays in "$@", for install.sh
    n=$#
    while [ "$n" -gt 0 ]; do
        a=$1
        shift
        n=$((n - 1))
        case "$a" in
        --release)
            [ "$n" -gt 0 ] || die "--release needs a tag, like v0.6.0"
            TAG=$1
            shift
            n=$((n - 1))
            ;;
        --release=*) TAG=${a#*=} ;;
        *)
            [ "$a" != --uninstall ] || REMOVE=1
            set -- "$@" "$a"
            ;;
        esac
    done

    [ "$(uname -s)-$(uname -m)" = Linux-aarch64 ] ||
        die "run this on the device itself (a ThinkSmart View or an Echo Show 5 with its Debian), not on a computer"
    for c in curl tar sha256sum awk; do
        command -v "$c" >/dev/null 2>&1 || die "$c is needed: apt-get install curl tar coreutils mawk"
    done
    SUDO=
    if [ "$(id -u)" != 0 ]; then
        command -v sudo >/dev/null 2>&1 || die "run it as root"
        SUDO=sudo
    fi

    if [ -z "$TAG" ]; then
        # .../releases/latest leads to .../releases/tag/<tag>
        URL=$(curl -fsSLI --retry 3 --max-time 60 -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest") ||
            die "GitHub does not answer: is the device on the network?"
        case "$URL" in
        */releases/tag/*) TAG=${URL##*/} ;;
        *) die "no latest release at https://github.com/$REPO/releases: name one with --release TAG" ;;
        esac
        NOW=$(sed -n 's/^version=//p' /opt/home-companion/VERSION 2>/dev/null) || NOW=
        if [ -n "$NOW" ] && [ -z "$REMOVE" ] && newer "$NOW" "${TAG#v}"; then
            die "home-companion $NOW is installed, newer than the latest release ${TAG#v}: nothing was changed (--release $TAG goes back to it)"
        fi
    fi
    case "$TAG" in
    *[!A-Za-z0-9._-]* | -* | .*) die "not a release tag: $TAG" ;;
    esac
    NAME=home-companion-${TAG#v}-arm64
    BASE=https://github.com/$REPO/releases/download/$TAG

    WORK=$(mktemp -d /var/tmp/home-companion-get.XXXXXX)
    # install.sh leaves nothing of root's in it: the bundle was unpacked by who runs this
    trap 'rm -rf "$WORK"' EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM HUP

    printf '==> home-companion %s: download\n' "$TAG"
    curl -fsSL --retry 3 --max-time 60 -o "$WORK/SHA256SUMS" "$BASE/SHA256SUMS" ||
        die "no release $TAG (or no SHA256SUMS in it) at https://github.com/$REPO/releases"
    curl -fL --retry 3 -sS -o "$WORK/$NAME.tar.gz" "$BASE/$NAME.tar.gz" || die "download of $NAME.tar.gz failed"
    WANT=$(awk -v n="$NAME.tar.gz" '$2 == n || $2 == "*" n { print tolower($1); exit }' "$WORK/SHA256SUMS")
    [ -n "$WANT" ] || die "$NAME.tar.gz is not in the release's SHA256SUMS"
    GOT=$(sha256sum "$WORK/$NAME.tar.gz" | cut -d' ' -f1)
    [ "$GOT" = "$WANT" ] || die "$NAME.tar.gz has SHA-256 $GOT, SHA256SUMS says $WANT: nothing was installed"
    tar -C "$WORK" -xzf "$WORK/$NAME.tar.gz" || die "the bundle does not unpack (is the disk full?)"
    rm -f "$WORK/$NAME.tar.gz"
    [ -x "$WORK/$NAME/install.sh" ] || die "no install.sh in the bundle"

    $SUDO "$WORK/$NAME/install.sh" --yes "$@"
}

main "$@"

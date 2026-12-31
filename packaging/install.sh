#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Installs, upgrades or removes home-companion on a ThinkSmart View running thinksmart-view-debian
# (Debian 13 arm64 with Mesa freedreno as the package mesa-freedreno) or on an Echo Show 5 (1st generation)
# running echo-show-debian (Debian 13 arm64, no GPU). It finds out which of the two it is on by itself.
# Run as root from the unpacked release bundle:
#
#   ./install.sh                     # the language and Home Assistant: on the device's screen
#   ./install.sh --language it --ha-url http://192.0.2.10:8123
#   ./install.sh --dry-run           # prints what it would do, changes nothing
#   ./install.sh --uninstall [--purge]
# On the device its copy, /opt/home-companion/install.sh, only removes: it needs no bundle.
#
# Idempotent: run it again (or a newer bundle's) to upgrade; the configuration in /etc/home-companion and
# the state in /var/lib/home-companion* are kept, the services restarted. Layout: packaging/README.md.
# The device must already be on the network (Wi-Fi is set when the system image is built).
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
PREFIX=/opt/home-companion
ETC=/etc/home-companion
UNITS=/etc/systemd/system
WEB_MESA_DROPIN=$UNITS/home-companion-web.service.d/mesa-gmem.conf
MESA_GMEM_FIXED=26.3.0-2
UDEV_RULE=/etc/udev/rules.d/99-home-companion-backlight.rules
NFT_FILE=/etc/nftables.d/home-companion.nft
FONTS_LINK=/usr/local/share/fonts/home-companion
ARCH_LIBS=/usr/lib/aarch64-linux-gnu
# Echo Show 5 only: what home-companion.service must not do there, and what the system does with the mute button
ECHO_DROPIN=$UNITS/home-companion.service.d/echoshow.conf
ECHO_AUDIO=/etc/default/echoshow-audio

# The Vosk model of each language the reflexes know (a characters/*/grammar/<lang>.toml in the bundle):
# language, model name (https://alphacephei.com/vosk/models, Apache-2.0), sha256 of its zip.
VOSK_URL=https://alphacephei.com/vosk/models
VOSK_MODELS="
it vosk-model-small-it-0.22 9ec65e75861d1c6c2e457cccd932705340dcdf233f5b239f00733b4de0bf3267
en vosk-model-small-en-us-0.15 30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498
nl vosk-model-small-nl-0.22 039811c3b829de64e4f123a9f684a53784005b212a346ac0b899dc7efce2ed0a
de vosk-model-small-de-0.15 b7e53c90b1f0a38456f4cd62b366ecd58803cd97cd42b06438e2c131713d5e43
"

# Debian packages: what the body and its helpers load (Mesa's libgbm/libEGL come from mesa-freedreno),
# what the installer itself uses (python3, curl), avahi-browse (the first-start screen finds Home Assistant
# with it), iw (the Wi-Fi's signal), and the AirPlay runtime (thinksmart-view-debian's
# AIRPLAY=1 layer). libdrm2 is the GPU's: only on the ThinkSmart View.
CORE_PACKAGES="libasound2t64 libstdc++6 libgcc-s1 libatomic1 python3 curl ca-certificates nftables avahi-daemon avahi-utils iw"
GPU_PACKAGES="libdrm2"
AIRPLAY_PACKAGES="gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav libgstreamer-plugins-bad1.0-0 libplist-2.0-4 libavahi-compat-libdnssd1 libssl3t64"
# Of gstreamer1.0-plugins-bad UxPlay needs only these two (the image's AIRPLAY=1 layer has them in a small
# gstreamer1.0-plugins-bad-airplay package; without it the whole gstreamer1.0-plugins-bad, ~210 MB)
AIRPLAY_BAD_PLUGINS="libgstvideoparsersbad.so libgstunixfd.so"
AIRPLAY_PLUGINS="libgstapp.so libgstaudioconvert.so libgstaudioresample.so libgstvideo4linux2.so libgstdebug.so libgstlibav.so $AIRPLAY_BAD_PLUGINS"
# The Echo Show 5 takes the music alone: some 220 MB, neither gstreamer1.0-plugins-good nor -bad (whose library
# brings Mesa and LLVM, another 200). What UxPlay asks for without the video:
# tools/airplay/uxplay-1.73.7-home-companion.patch, check_plugins.
ECHO_AIRPLAY_PACKAGES="gstreamer1.0-plugins-base gstreamer1.0-libav libplist-2.0-4 libavahi-compat-libdnssd1 libssl3t64"
ECHO_AIRPLAY_PLUGINS="libgstcoreelements.so libgstapp.so libgstlibav.so libgstaudioconvert.so libgstaudioresample.so libgstvolume.so"
# Room that must stay free there besides what echo_room counts, in KiB
ECHO_AIRPLAY_SPARE=65536
# Updates from the screen (home-companion-update.sh): where it unpacks this bundle, what it keeps of the version
# before, how it says it goes
UPDATE_WORK=/var/tmp/home-companion-update
UPDATE_KEEP=/var/lib/home-companion-update/previous
UPDATE_STATUS=/var/lib/home-companion/update/status
# In [airplay] of a configuration from before the Echo Show 5 had AirPlay: install.sh has set `enabled` once
AIRPLAY_MARK="Set by install.sh when the Echo Show 5 got AirPlay"
WPE_MIN=2.54

usage() {
    cat <<'EOF'
usage: install.sh [options]

Nothing is asked (but whether to keep an existing configuration): the language and Home Assistant's
address are chosen on the device's screen at first start unless given here.

  --language it|en|nl|de|ja   the language
  --name NAME           the device's name in Home Assistant and in the AirPlay menu (default Alfred)
  --ha-url URL          Home Assistant's address, http://host:8123
  --no-airplay          no AirPlay receiver (default: on when the system has the AirPlay runtime,
                        thinksmart-view-debian AIRPLAY=1; on an Echo Show 5 always, for music only: no
                        screen mirroring there)
  --airplay             AirPlay on, installing its runtime's Debian packages when they are missing (an
                        Echo Show 5 does so by itself, some 220 MB, and leaves AirPlay off when there is
                        no room for them)
  --no-web              no Home Assistant view on the screen (default: on when the system has
                        WPE WebKit 2.54, thinksmart-view-debian WEB=1)
  --web                 the view on, or stop when WPE WebKit 2.54 is missing
                        (an Echo Show 5 has no such view: --web stops)
  --no-reflexes         no reflexes: the Vosk models are not downloaded
  --keep-config         keep an existing configuration without asking (the default with --yes)
  --new-config          write a new configuration over an existing one (the old one is kept as *.prev)
  --yes, -y             do not ask whether to keep an existing configuration: keep it (also when
                        standard input is not a terminal)
  --dry-run             print what would be done, change nothing
  --uninstall           stop and remove home-companion (configuration and state are kept)
  --purge               with --uninstall: also the configuration, the state and the users
  -h, --help            this text
EOF
}

LANGUAGE='' DEVICE_NAME='' HA_URL='' AIRPLAY='' WEB='' REFLEXES=yes CONFIG_MODE='' YES='' DRY='' UNINSTALL='' PURGE=''
_keep=''
while [ $# -gt 0 ]; do
    case "$1" in
    --language) LANGUAGE=${2:?--language needs a value}; shift ;;
    --language=*) LANGUAGE=${1#*=} ;;
    --name) DEVICE_NAME=${2:?--name needs a value}; shift ;;
    --name=*) DEVICE_NAME=${1#*=} ;;
    --ha-url) HA_URL=${2:?--ha-url needs a value}; shift ;;
    --ha-url=*) HA_URL=${1#*=} ;;
    --airplay) AIRPLAY=yes ;;
    --no-airplay) AIRPLAY=no ;;
    --web) WEB=yes ;;
    --no-web) WEB=no ;;
    --no-reflexes) REFLEXES=no ;;
    --keep-config) CONFIG_MODE=keep ;;
    --new-config) CONFIG_MODE=new ;;
    --yes | -y) YES=1 ;;
    --dry-run) DRY=1 ;;
    --uninstall) UNINSTALL=1 ;;
    --purge) PURGE=1 ;;
    -h | --help) usage; exit 0 ;;
    *) echo "install.sh: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done
[ -t 0 ] || YES=1

say() { printf '==> %s\n' "$*"; }
note() { printf '    %s\n' "$*"; }
warn() { printf 'WARNING: %s\n' "$*" >&2; }
die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }
# A change to the system: printed in a dry run, done otherwise.
run() {
    if [ -n "$DRY" ]; then
        printf '    + %s\n' "$*"
    else
        "$@"
    fi
}
installed() { dpkg-query -W -f='${Status}' "$1" 2>/dev/null | grep -q 'install ok installed'; }
pkg_version() { dpkg-query -W -f='${Version}' "$1" 2>/dev/null; }
have_unit() { [ -f "$UNITS/$1" ]; }

kib() { du -sk "$@" 2>/dev/null | awk '{ n = $1 } END { print n + 0 }'; } # of the last one, what it alone holds
# What apt and dpkg left half done (the power gone in the middle of it) stops every installation after
dpkg_repair() {
    [ -n "$(dpkg --audit 2>/dev/null)" ] || ls /var/lib/dpkg/updates/[0-9]* >/dev/null 2>&1 || return 0
    say "dpkg was interrupted: finishing what it had begun"
    run env DEBIAN_FRONTEND=noninteractive dpkg --configure -a ||
        run env DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-remove --fix-broken ||
        warn "dpkg could not finish: see dpkg --audit"
}

# yesno VAR "question" yes|no: on a terminal the answer (Enter = the default); with --yes the default.
yesno() {
    if [ -n "$YES" ]; then
        eval "$1=\$3"
        return
    fi
    while :; do
        printf '%s (yes/no) [%s]: ' "$2" "$3"
        read -r _yn || _yn=
        [ -n "$_yn" ] || _yn=$3
        case "$_yn" in
        y | yes) eval "$1=yes"; return ;;
        n | no) eval "$1=no"; return ;;
        esac
        echo "    yes or no"
    done
}

# To remove no bundle is needed: the copy in $PREFIX does it
if [ -z "$UNINSTALL" ]; then
    { [ -f "$HERE/VERSION" ] && [ -d "$HERE/opt" ]; } || die "run install.sh from the unpacked release bundle ($HERE has no VERSION/opt); from here only --uninstall [--purge]"
    BUNDLE_VERSION=$(sed -n 's/^version=//p' "$HERE/VERSION")
fi
if [ "$(id -u)" != 0 ]; then
    [ -n "$DRY" ] || die "run it as root"
    warn "not root: a dry run only, some checks may be incomplete"
fi
[ -n "$DRY" ] && say "dry run: nothing is changed"

# Which device this is, from the image's VARIANT_ID (os-release): echo-show-debian writes echo-show-5
# (1st generation) or echo-show-5-gen2, thinksmart-view-debian writes none. The two Echo take the same files; the 2nd
# generation's system ignores MUTE_BUTTON, its kernel always cuts the microphones by itself.
# in a subshell: os-release's variables stay out of this script
# shellcheck disable=SC1091
VARIANT=$(. /etc/os-release 2>/dev/null && echo "${VARIANT_ID:-}") || VARIANT=
case "$VARIANT" in
"" | thinksmart-view) DEVICE=thinksmart ;;
echo-show-5 | echo-show-5-gen2) DEVICE="echo" ;;
*) DEVICE=unknown ;;
esac

# mute_button program|power: what a short press of the Echo Show 5's mute button does. "program" leaves it to
# home-companion (it stops listening and shows it), "power" is the system's own. The service that reads it
# restarts only when it changes.
mute_button() {
    if [ ! -f "$ECHO_AUDIO" ]; then
        warn "no $ECHO_AUDIO: the mute button stays as the system has it"
        return
    fi
    [ "$(sed -n 's/^MUTE_BUTTON=//p' "$ECHO_AUDIO" | tail -n 1)" = "$1" ] && return
    if grep -q '^MUTE_BUTTON=' "$ECHO_AUDIO"; then
        run sed -i "s/^MUTE_BUTTON=.*/MUTE_BUTTON=$1/" "$ECHO_AUDIO"
    elif [ -n "$DRY" ]; then
        printf '    + add MUTE_BUTTON=%s to %s\n' "$1" "$ECHO_AUDIO"
    else
        printf 'MUTE_BUTTON=%s\n' "$1" >>"$ECHO_AUDIO"
    fi
    run systemctl try-restart echoshow-audio.service || warn "echoshow-audio.service did not restart: see journalctl -u echoshow-audio"
}

# ---------------------------------------------------------------- uninstall
if [ -n "$UNINSTALL" ]; then
    say "removing home-companion $(sed -n 's/^version=//p' "$PREFIX/VERSION" 2>/dev/null || echo '(unknown version)')"
    have_unit home-companion-panel.socket && run systemctl disable --now home-companion-panel.socket home-companion-panel.service
    for u in home-companion-web home-companion-brain home-companion; do
        have_unit "$u.service" && run systemctl disable --now "$u.service"
    done
    have_unit home-companion-update.path && run systemctl disable --now home-companion-update.path
    for f in "$UNITS/home-companion.service" "$UNITS/home-companion-web.service" "$UNITS/home-companion-brain.service" "$UNITS/home-companion-update.service" "$UNITS/home-companion-update.path" "$UNITS/home-companion-panel.socket" "$UNITS/home-companion-panel.service" "$UDEV_RULE" "$WEB_MESA_DROPIN"; do
        [ -e "$f" ] && run rm -f "$f"
    done
    [ -d "$UNITS/home-companion.service.wants" ] && run rm -rf "$UNITS/home-companion.service.wants"
    if [ "$DEVICE" = echo ]; then
        if [ -e "$ECHO_DROPIN" ]; then
            run rm -f "$ECHO_DROPIN"
            # the directory too, unless it holds a drop-in of the user's
            run rmdir --ignore-fail-on-non-empty "${ECHO_DROPIN%/*}"
        fi
        mute_button power
    fi
    if [ -e "$NFT_FILE" ]; then
        run rm -f "$NFT_FILE"
        systemctl -q is-active nftables 2>/dev/null && run systemctl reload nftables
    fi
    [ -L "$FONTS_LINK" ] && run rm -f "$FONTS_LINK"
    # the programs, and the copy of the ones before that the updater keeps (home-companion-update.sh, KEEP)
    for d in "$PREFIX" /var/lib/home-companion-update; do
        [ -e "$d" ] && run rm -rf "$d"
    done
    run systemctl daemon-reload
    run udevadm control --reload
    if [ -n "$PURGE" ]; then
        for d in "$ETC" /var/lib/home-companion /var/lib/home-companion-brain /var/lib/home-companion-web /var/cache/home-companion-web; do
            [ -e "$d" ] && run rm -rf "$d"
        done
        for u in home-companion home-companion-web home-companion-brain home-companion-panel; do
            getent passwd "$u" >/dev/null && run userdel "$u"
            getent group "$u" >/dev/null && run groupdel "$u"
        done
        say "removed, configuration, state and users included"
    else
        say "removed; kept: $ETC, /var/lib/home-companion, -brain and -web, /var/cache/home-companion-web, the users (--uninstall --purge removes them)"
    fi
    note "Debian packages installed for home-companion stay (apt-get autoremove does not know them)."
    exit 0
fi

# ---------------------------------------------------------------- the system
say "home-companion $BUNDLE_VERSION"
[ "$(dpkg --print-architecture 2>/dev/null)" = arm64 ] || die "this bundle is for arm64 Debian; this system is $(dpkg --print-architecture 2>/dev/null || uname -m)"
# in a subshell: os-release's variables (NAME, VERSION...) stay out of this script
# shellcheck disable=SC1091
OS=$(. /etc/os-release && echo "${ID:-}-${VERSION_ID:-} ${PRETTY_NAME:-unknown}")
case "$OS" in debian-13\ *) ;; *) die "needs Debian 13 (trixie); this is ${OS#* }" ;; esac
[ -d /run/systemd/system ] || die "needs systemd"
case "$DEVICE" in
thinksmart)
    installed mesa-freedreno || die "mesa-freedreno is not installed: home-companion needs thinksmart-view-debian's Mesa (v0.3-rc3 or later)"
    note "Debian 13 arm64, mesa-freedreno $(pkg_version mesa-freedreno)"
    [ -e "$ARCH_LIBS/libgbm.so.1" ] || ldconfig -p 2>/dev/null | grep -q 'libgbm\.so\.1 ' || die "libgbm.so.1 is missing (mesa-freedreno should provide it)"
    # the body that draws with the GPU (and falls back to the framebuffer)
    BODY=home-companion
    CORE_PACKAGES="$CORE_PACKAGES $GPU_PACKAGES"
    ;;
echo)
    note "Debian 13 arm64, Echo Show 5"
    # the body without the GPU code: the other one needs libgbm.so.1 to start at all
    BODY=home-companion-software
    [ -x "$HERE/opt/$BODY" ] || die "this bundle has no opt/$BODY: it is not for the Echo Show 5"
    [ "$WEB" != yes ] || die "--web: the Echo Show 5 has no Home Assistant view"
    WEB=no
    AIRPLAY_PACKAGES=$ECHO_AIRPLAY_PACKAGES AIRPLAY_PLUGINS=$ECHO_AIRPLAY_PLUGINS AIRPLAY_BAD_PLUGINS=
    ;;
*) die "unknown device \"$VARIANT\" (VARIANT_ID in /etc/os-release): home-companion installs on a ThinkSmart View with thinksmart-view-debian or an Echo Show 5 with echo-show-debian" ;;
esac

PREVIOUS=$(sed -n 's/^version=//p' "$PREFIX/VERSION" 2>/dev/null || true)
if [ -n "$PREVIOUS" ]; then
    note "installed now: $PREVIOUS"
elif [ -x "$PREFIX/home-companion" ]; then
    note "installed: an earlier copy without a version (upgrade)"
fi

# What the system offers
WEB_AVAILABLE=no WEB_WHY=
if [ "$DEVICE" = echo ]; then
    WEB_WHY="not on the Echo Show 5"
elif [ ! -x "$HERE/opt/home-companion-web" ]; then
    WEB_WHY="the bundle has no web helper"
elif ! installed libwpewebkit-2.0-1; then
    WEB_WHY="WPE WebKit is not installed (thinksmart-view-debian built with WEB=1)"
elif ! dpkg --compare-versions "$(pkg_version libwpewebkit-2.0-1)" ge "$WPE_MIN"; then
    WEB_WHY="WPE WebKit $(pkg_version libwpewebkit-2.0-1) is older than $WPE_MIN (Debian's own does not work with Mesa 26)"
else
    WEB_AVAILABLE=yes
fi
AIRPLAY_RUNTIME=yes AIRPLAY_MISSING=
for p in $AIRPLAY_PLUGINS; do
    [ -e "$ARCH_LIBS/gstreamer-1.0/$p" ] || { AIRPLAY_RUNTIME=no; AIRPLAY_MISSING="$AIRPLAY_MISSING $p"; }
done
for l in libplist-2.0.so.4 libdns_sd.so.1; do
    [ -e "$ARCH_LIBS/$l" ] || { AIRPLAY_RUNTIME=no; AIRPLAY_MISSING="$AIRPLAY_MISSING $l"; }
done

# ---------------------------------------------------------------- the configuration
# What a kept configuration says of AirPlay on the Echo Show 5: "on", "off", or "never" chosen. Before AirPlay came
# there every configuration had `enabled = false` (or no [airplay] at all), and nobody had decided it. It counts as
# chosen with our mark or with any key besides `enabled` (`video` is in every newer configuration), and when it is
# written in a way not read here.
airplay_state() {
    awk -v mark="$AIRPLAY_MARK" '
        /^[[:space:]]*airplay[[:space:]]*[.=]/ && !s { chosen = 1 }
        /^[[:space:]]*\[/ { s = $0; sub(/#.*/, "", s); gsub(/[[:space:]]/, "", s); next }
        s != "[airplay]" { next }
        index($0, mark) { chosen = 1 }
        /^[[:space:]]*enabled[[:space:]]*=[[:space:]]*true/ { on = 1 }
        /^[[:space:]]*[^#[:space:]]/ && !/^[[:space:]]*enabled[[:space:]]*=/ { chosen = 1 }
        END { print !chosen ? "never" : on ? "on" : "off" }' "$ETC/home-companion.toml"
}
# airplay_set true|false: `enabled` of [airplay] in the kept configuration, with our mark; the rest stays as it is.
# Only `enabled`, which every version knows: a version the updater puts back must be able to read the file.
airplay_set() {
    f=$ETC/home-companion.toml
    if [ -n "$DRY" ]; then
        printf '    + [airplay] enabled = %s in %s\n' "$1" "$f"
        return
    fi
    cp -p "$f" "$f.new" # its owner and mode
    awk -v v="$1" -v mark="# $AIRPLAY_MARK: a choice made here afterwards stays" '
        function put() { if (!marked) print mark; print "enabled = " v; done = 1 }
        index($0, mark) { marked = 1 }
        in_it && !done && /^[[:space:]]*enabled[[:space:]]*=/ {
            if (!marked) print mark
            sub(/=[[:space:]]*(true|false)/, "= " v)
            done = 1
        }
        in_it && !done && /^[[:space:]]*\[/ { put(); print "" }
        /^[[:space:]]*\[/ { h = $0; sub(/#.*/, "", h); gsub(/[[:space:]]/, "", h); in_it = (h == "[airplay]") }
        { print }
        END { if (!done) { if (!in_it) print "\n[airplay]"; put() } }' "$f" >"$f.new"
    # nothing else may have changed, and the body must still be able to read it
    if python3 -I - "$f" "$f.new" "$1" 2>/dev/null <<'EOF'
import sys, tomllib
old, new = (tomllib.load(open(p, "rb")) for p in sys.argv[1:3])
old.setdefault("airplay", {})["enabled"] = sys.argv[3] == "true"
sys.exit(old != new)
EOF
    then
        cp -p "$f" "$f.prev"
        mv -f "$f.new" "$f"
    else
        rm -f "$f.new"
        warn "AirPlay: $f is written in a way install.sh does not change: set enabled = $1 under [airplay] by hand"
    fi
}
AIRPLAY_STATE=
CONFIG_EXISTS=no
[ -f "$ETC/home-companion.toml" ] && CONFIG_EXISTS=yes
if [ "$CONFIG_EXISTS" = yes ]; then
    if [ -z "$CONFIG_MODE" ]; then
        yesno _keep "A configuration exists ($ETC/home-companion.toml). Keep it?" yes
        if [ "$_keep" = yes ]; then CONFIG_MODE=keep; else CONFIG_MODE=new; fi
    fi
else
    CONFIG_MODE=new
fi

if [ "$CONFIG_MODE" = new ]; then
    # Nothing is asked: the language and Home Assistant's address are chosen on the device's screen at
    # first start unless given here; the name is the character's
    case "$LANGUAGE" in "" | it | en | nl | de | ja) ;; *) die "--language: it, en, nl, de or ja, not $LANGUAGE" ;; esac
    [ -n "$DEVICE_NAME" ] || DEVICE_NAME=Alfred
    case "$DEVICE_NAME" in *'"'* | *\\* | *'|'* | *'&'*) die "--name: no quotes, backslashes, | or &" ;; esac
    HA_URL=${HA_URL%/}
    case "$HA_URL" in
    "" | http://?* | https://?*) ;;
    *) die "--ha-url: an http:// or https:// address, not $HA_URL" ;;
    esac
    case "$HA_URL" in *'"'* | *' '* | *'|'* | *'&'*) die "--ha-url: no quotes, spaces, | or &" ;; esac
    note "name \"$DEVICE_NAME\", language ${LANGUAGE:-chosen on the screen}, Home Assistant ${HA_URL:-found from the screen}"

    if [ "$AIRPLAY" = yes ]; then
        :
    elif [ "$AIRPLAY" = no ]; then
        :
    elif [ "$DEVICE" = echo ]; then
        AIRPLAY=yes
        note "AirPlay: on, music only (--no-airplay turns it off)"
    elif [ "$AIRPLAY_RUNTIME" = yes ]; then
        AIRPLAY=yes
        note "AirPlay: on (the system has the AirPlay runtime; --no-airplay turns it off)"
    else
        AIRPLAY=no
        note "AirPlay: off, the system has no AirPlay runtime (thinksmart-view-debian AIRPLAY=1; or --airplay installs it)"
    fi
    if [ "$WEB" = yes ]; then
        [ "$WEB_AVAILABLE" = yes ] || die "--web: $WEB_WHY"
    elif [ "$WEB" = no ]; then
        :
    elif [ "$WEB_AVAILABLE" = yes ]; then
        WEB=yes
        note "Home Assistant view: on (WPE WebKit $(pkg_version libwpewebkit-2.0-1); --no-web turns it off)"
    else
        WEB=no
        note "Home Assistant view: off, $WEB_WHY"
    fi
    if [ "$WEB" = yes ] && [ -z "$HA_URL" ]; then
        # The view waits for Home Assistant's address: the first-start screen finds it.
        note "Home Assistant view: on, it opens once the screen has found Home Assistant"
    fi
else
    # Kept: the features as they are in it
    note "configuration kept"
    if [ "$DEVICE" = echo ]; then
        # Installations made by hand before this installer knew the Echo Show 5 had the updates off
        if awk '/^[[:space:]]*\[/ { s = $0; gsub(/[[:space:]]/, "", s) }
            s ~ /^\[update\]/ && /^[[:space:]]*check[[:space:]]*=[[:space:]]*false/ { f = 1 }
            END { exit !f }' "$ETC/home-companion.toml"; then
            warn "[update] check = false in $ETC/home-companion.toml: Settings -> About does not look for new versions by itself; remove the line to have them announced"
        fi
        AIRPLAY_STATE=$(airplay_state)
        case "${AIRPLAY:-$AIRPLAY_STATE}" in
        yes | no) ;;
        on) AIRPLAY=yes ;;
        off) AIRPLAY=no; note "AirPlay: off, as in the configuration (--airplay turns it on)" ;;
        never) AIRPLAY=yes; note "AirPlay: on, music only: new on the Echo Show 5 (--no-airplay leaves it off)" ;;
        esac
    else
        grep -A3 '^\[airplay\]' "$ETC/home-companion.toml" 2>/dev/null | grep -q '^enabled *= *true' && AIRPLAY=${AIRPLAY:-yes}
    fi
    AIRPLAY=${AIRPLAY:-no}
fi
[ "$AIRPLAY" = yes ] && [ "$AIRPLAY_RUNTIME" = no ] && [ "$DEVICE" != echo ] && note "AirPlay runtime missing:$AIRPLAY_MISSING"

# ---------------------------------------------------------------- Debian packages
dpkg_repair
MISSING=
for p in $CORE_PACKAGES; do installed "$p" || MISSING="$MISSING $p"; done
# (the Echo Show 5's come after the files: echo_airplay)
if [ "$AIRPLAY" = yes ] && [ "$DEVICE" != echo ]; then
    for p in $AIRPLAY_PACKAGES; do installed "$p" || MISSING="$MISSING $p"; done
    for p in $AIRPLAY_BAD_PLUGINS; do
        if [ ! -e "$ARCH_LIBS/gstreamer-1.0/$p" ]; then
            MISSING="$MISSING gstreamer1.0-plugins-bad"
            warn "AirPlay: $p missing, gstreamer1.0-plugins-bad (~210 MB) will be installed; thinksmart-view-debian's gstreamer1.0-plugins-bad-airplay .deb is the small way"
            break
        fi
    done
fi
if [ -n "$MISSING" ]; then
    say "Debian packages to install:$MISSING"
    if ! ls /var/lib/apt/lists/*_Packages >/dev/null 2>&1; then
        run apt-get update -q
    fi
    # shellcheck disable=SC2086
    if SIM=$(apt-get -s -q install --no-install-recommends $MISSING 2>&1); then
        if printf '%s\n' "$SIM" | grep -q '^Remv '; then
            printf '%s\n' "$SIM" | grep '^Remv ' >&2
            die "apt would remove the packages above (mesa-freedreno must stay): install$MISSING by hand, then run install.sh again"
        fi
        note "$(printf '%s\n' "$SIM" | grep -c '^Inst ') packages, nothing removed"
        # shellcheck disable=SC2086
        if ! run env DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends $MISSING; then
            # old package lists name files the mirror no longer has: once more with new ones
            warn "apt did not install them: again, with new package lists"
            run apt-get update -q
            # shellcheck disable=SC2086
            run env DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends --no-remove $MISSING ||
                die "apt cannot install$MISSING"
        fi
    elif [ -n "$DRY" ]; then
        warn "apt cannot install$MISSING yet (no package lists?): a real run updates them first"
    else
        printf '%s\n' "$SIM" | tail -n 5 >&2
        die "apt cannot install$MISSING"
    fi
else
    note "Debian packages: all there"
fi

# The Echo Show 5 has no Mesa image to rely on: every library must be there before anything is replaced
if [ "$DEVICE" = echo ]; then
    for b in "$BODY" home-companion-brain home-companion-reflex home-companion-panel; do
        LACK=$(LD_LIBRARY_PATH=$HERE/opt/lib ldd "$HERE/opt/$b" 2>/dev/null | awk '/not found/ {print $1}' | tr '\n' ' ')
        [ -z "$LACK" ] && continue
        [ -n "$DRY" ] || die "$b: missing libraries: $LACK(nothing was replaced)"
        warn "$b: missing libraries: $LACK(a real run installs the packages first, and stops if they are still missing)"
    done
fi

# ---------------------------------------------------------------- users
ensure_user() { # name home
    if ! getent passwd "$1" >/dev/null; then
        run useradd --system --home-dir "$2" --no-create-home --shell /usr/sbin/nologin --user-group "$1"
    fi
}
say "users"
ensure_user home-companion /var/lib/home-companion
ensure_user home-companion-brain /var/lib/home-companion-brain
GROUPS_OF_BODY="home-companion-brain home-companion-web home-companion-panel"
if [ "$DEVICE" = echo ]; then
    GROUPS_OF_BODY="home-companion-brain home-companion-panel"
else
    ensure_user home-companion-web /var/lib/home-companion-web
fi
# the browser panel's process: no home, no state; it only reaches the body's panel.sock
ensure_user home-companion-panel /nonexistent
# the body reaches the brain's and the web helper's sockets through their groups; it is in the
# panel's group to give its panel.sock to it (0660, group home-companion-panel)
for g in $GROUPS_OF_BODY; do
    if ! id -nG home-companion 2>/dev/null | tr ' ' '\n' | grep -qx "$g"; then
        run usermod -aG "$g" home-companion
    fi
done

# ---------------------------------------------------------------- files
# put SRC DEST MODE: the new file next to the old, then renamed over it (a running program keeps its copy)
put() {
    run install -m "$3" "$1" "$2.new"
    run mv -f "$2.new" "$2"
}
# tree SRC DEST: DEST becomes a copy of SRC
tree() {
    run rm -rf "$2.new" "$2.old"
    run cp -R "$1" "$2.new"
    run chown -R root:root "$2.new"
    run chmod -R u+rwX,go+rX,go-w "$2.new"
    [ -e "$2" ] && run mv "$2" "$2.old"
    run mv "$2.new" "$2"
    run rm -rf "$2.old"
}
say "files in $PREFIX"
run install -d -m 0755 "$PREFIX" "$PREFIX/lib" "$PREFIX/airplay" "$PREFIX/reflex"
put "$HERE/opt/$BODY" "$PREFIX/home-companion" 0755
for b in home-companion-brain home-companion-reflex home-companion-panel; do
    put "$HERE/opt/$b" "$PREFIX/$b" 0755
done
put "$HERE/opt/lib/libvosk.so" "$PREFIX/lib/libvosk.so" 0755
# Updates from the screen (Settings -> Info): the root side (crates/home-companion/src/update.rs)
put "$HERE/packaging/home-companion-update.sh" "$PREFIX/home-companion-update.sh" 0755
# To remove it all without the bundle
put "$HERE/install.sh" "$PREFIX/install.sh" 0755
# A reboot for an audio that does not start (crates/home-companion/src/audio_down.rs): home-companion.service
put "$HERE/packaging/home-companion-audio-reboot.sh" "$PREFIX/home-companion-audio-reboot.sh" 0755
put "$HERE/opt/airplay/uxplay" "$PREFIX/airplay/uxplay" 0755
if [ "$WEB_AVAILABLE" = yes ]; then
    put "$HERE/opt/home-companion-web" "$PREFIX/home-companion-web" 0755
fi
tree "$HERE/opt/characters" "$PREFIX/characters"
tree "$HERE/opt/locales" "$PREFIX/locales"
# The background sounds (Ogg recordings with their credits), read beside the locales.
if [ -d "$HERE/opt/sounds" ]; then
    tree "$HERE/opt/sounds" "$PREFIX/sounds"
fi
# The Japanese font, where fontconfig looks: a link, so that it goes back with the rest of $PREFIX.
if [ -d "$HERE/opt/fonts" ]; then
    tree "$HERE/opt/fonts" "$PREFIX/fonts"
    run install -d -m 0755 "${FONTS_LINK%/*}"
    run ln -sfn "$PREFIX/fonts" "$FONTS_LINK"
fi
# The board's icons (Material Design Icons), read beside the locales.
if [ -d "$HERE/opt/icons" ]; then
    tree "$HERE/opt/icons" "$PREFIX/icons"
fi

# ---------------------------------------------------------------- Vosk models
# ensure_model LANG NAME SHA256: /opt/home-companion/reflex/LANG, downloaded, checked and slimmed once
ensure_model() {
    dest=$PREFIX/reflex/$1
    if [ -f "$dest/graph/words.txt" ] && [ -f "$dest/am/final.mdl" ]; then
        src=$(cat "$dest/.model" 2>/dev/null || true)
        if [ -z "$src" ] || [ "$src" = "$2" ]; then
            note "$1: $2 already there"
            return
        fi
    fi
    note "$1: $2 (download, check, slim)"
    [ -n "$DRY" ] && { printf '    + curl %s/%s.zip, unzip, slim-vosk-model.py, %s\n' "$VOSK_URL" "$2" "$dest"; return; }
    work=$PREFIX/reflex/.download-$1
    rm -rf "$work"
    mkdir -p "$work"
    curl -fL --retry 3 -sS -o "$work/$2.zip" "$VOSK_URL/$2.zip" || die "download of $2 failed"
    got=$(sha256sum "$work/$2.zip" | cut -d' ' -f1)
    [ "$got" = "$3" ] || die "$2.zip: sha256 $got, expected $3"
    python3 -I -m zipfile -e "$work/$2.zip" "$work/" || die "$2.zip: cannot unpack"
    python3 -I "$HERE/tools/slim-vosk-model.py" "$work/$2" >/dev/null || die "$2: slimming failed"
    rm -f "$work/$2.Gr.fst" "$work/$2.zip"
    echo "$2" >"$work/$2/.model"
    chown -R root:root "$work/$2"
    chmod -R u=rwX,go=rX "$work/$2"
    rm -rf "$dest"
    mv "$work/$2" "$dest"
    rm -rf "$work"
}
if [ "$REFLEXES" = yes ]; then
    say "Vosk models for the reflexes"
    LANGS=$(for g in "$HERE"/opt/characters/*/grammar/*.toml; do [ -e "$g" ] && basename "$g" .toml; done | sort -u)
    for l in $LANGS; do
        line=$(printf '%s\n' "$VOSK_MODELS" | awk -v l="$l" '$1 == l')
        if [ -z "$line" ]; then
            warn "no Vosk model known for '$l' (VOSK_MODELS in install.sh): no reflexes in that language"
            continue
        fi
        # shellcheck disable=SC2086
        ensure_model $line
    done
else
    note "reflexes: no models (--no-reflexes)"
fi

# ---------------------------------------------------------------- systemd, udev, firewall
say "services, udev rule, firewall"
put "$HERE/packaging/home-companion.service" "$UNITS/home-companion.service" 0644
if [ "$DEVICE" = echo ]; then
    run install -d -m 0755 "${ECHO_DROPIN%/*}"
    put "$HERE/packaging/echo-show-5.service.conf" "$ECHO_DROPIN" 0644
fi
put "$HERE/packaging/home-companion-brain.service" "$UNITS/home-companion-brain.service" 0644
put "$HERE/packaging/home-companion-update.service" "$UNITS/home-companion-update.service" 0644
put "$HERE/packaging/home-companion-update.path" "$UNITS/home-companion-update.path" 0644
put "$HERE/packaging/home-companion-panel.socket" "$UNITS/home-companion-panel.socket" 0644
put "$HERE/packaging/home-companion-panel.service" "$UNITS/home-companion-panel.service" 0644
# where the body asks for an update (the path unit watches it) and the service says how it goes
run install -d -m 0750 -o home-companion -g home-companion /var/lib/home-companion/update
if [ "$WEB_AVAILABLE" = yes ]; then
    put "$HERE/packaging/home-companion-web.service" "$UNITS/home-companion-web.service" 0644
    # mesa-freedreno 26.3.0-2 fixes freedreno's GMEM loop: the browser no longer needs sysmem rendering
    if dpkg --compare-versions "$(pkg_version mesa-freedreno)" ge "$MESA_GMEM_FIXED" 2>/dev/null; then
        run mkdir -p "$UNITS/home-companion-web.service.d"
        if [ -n "$DRY" ]; then
            printf '    + write %s\n' "$WEB_MESA_DROPIN"
        else
            printf '# written by install.sh: mesa-freedreno %s has the GMEM fix\n[Service]\nEnvironment=FD_MESA_DEBUG=\n' \
                "$(pkg_version mesa-freedreno)" > "$WEB_MESA_DROPIN"
        fi
    elif [ -e "$WEB_MESA_DROPIN" ]; then
        run rm -f "$WEB_MESA_DROPIN"
    fi
elif have_unit home-companion-web.service; then
    run systemctl disable home-companion-web.service
    run rm -f "$UNITS/home-companion-web.service"
fi
# The Echo Show 5's light is not a "backlight" for the kernel: its system has a rule of its own
if [ "$DEVICE" != echo ]; then
    put "$HERE/packaging/99-home-companion-backlight.rules" "$UDEV_RULE" 0644
    run udevadm control --reload
    run udevadm trigger -s backlight
fi
if [ -d /etc/nftables.d ] && grep -qs 'nftables.d' /etc/nftables.conf; then
    if [ -e "$NFT_FILE" ] && cmp -s "$HERE/packaging/home-companion.nft" "$NFT_FILE"; then
        note "firewall: $NFT_FILE unchanged"
    else
        [ -e "$NFT_FILE" ] && run cp -p "$NFT_FILE" "$NFT_FILE.prev"
        put "$HERE/packaging/home-companion.nft" "$NFT_FILE" 0644
        if [ -n "$DRY" ]; then
            printf '    + nft -c -f /etc/nftables.conf && systemctl reload nftables\n'
        elif nft -c -f /etc/nftables.conf; then
            rm -f "$NFT_FILE.prev"
            systemctl -q is-active nftables && systemctl reload nftables
        else
            if [ -e "$NFT_FILE.prev" ]; then mv -f "$NFT_FILE.prev" "$NFT_FILE"; else rm -f "$NFT_FILE"; fi
            die "the firewall rejects $NFT_FILE (left as it was): see the nft error above"
        fi
    fi
else
    warn "this system's firewall does not include /etc/nftables.d/*.nft (thinksmart-view-debian before v0.3-rc2): open TCP 8124, 8125, 10700, 10701 (and AirPlay TCP 6010-6011, UDP 6010-6012; Music Assistant TCP 8928) from the LAN by hand"
fi

# An upgrade is whole from here on: whatever stops the rest leaves the new version, not half of each
run install -m 0644 "$HERE/VERSION" "$PREFIX/VERSION"
run systemctl daemon-reload

# ---------------------------------------------------------------- AirPlay on the Echo Show 5
# Its packages, last of all that takes room and time: the device has little, and minutes of dpkg are long enough for
# someone to pull the plug. What stops them (no room, no network) leaves AirPlay off and says why; everything else is
# installed all the same.
#
# echo_room INSTALLED DOWNLOAD (KiB): false when they do not fit, WHY says it. They must not take the room of the
# version before, put back when the new one does not stay up, nor of the next update from the screen.
echo_room() {
    bundle=$(kib "$HERE")
    keep=0
    if [ -z "$DRY" ]; then
        case "$HERE" in "$UPDATE_WORK"/*)
            # Nothing after this reads the programs of the bundle, nor (with the updater of a version before this
            # one) its archive.
            rm -rf "$HERE/opt"
            rm -f "$HERE.tar.gz"
            # That updater keeps a whole copy, the speech models too: the same files are one.
            old=$UPDATE_KEEP/opt/reflex
            if [ -d "$old" ] && diff -rq "$old" "$PREFIX/reflex" >/dev/null 2>&1; then
                rm -rf "$old.new"
                if cp -al "$PREFIX/reflex" "$old.new" 2>/dev/null; then
                    rm -rf "$old"
                    mv "$old.new" "$old"
                else
                    rm -rf "$old.new"
                fi
            fi
            # and copies it once more to put it back
            keep=$(kib "$UPDATE_KEEP/opt") ;;
        esac
    fi
    # What goes by itself before the next update takes its room: this bundle, and the version kept (what it does not
    # share with the one installed)
    goes=0
    case "$HERE" in /var/tmp/home-companion-*) goes=$(kib "$HERE") ;; esac
    [ ! -d "$UPDATE_KEEP/opt" ] || goes=$((goes + $(kib "$PREFIX" "$UPDATE_KEEP/opt")))
    # The next update: a bundle like this one, and its archive or the programs kept
    next=$((2 * bundle - goes))
    must=$2
    [ "$must" -ge "$keep" ] || must=$keep
    [ "$must" -ge "$next" ] || must=$next
    must=$((must + $1 + ECHO_AIRPLAY_SPARE))
    free=$(df -Pk "$ARCH_LIBS" | awk 'NR == 2 { print $4 }')
    note "$(($1 / 1024)) MB, $(($2 / 1024)) MB of download; $((must / 1024)) MB must be free, $((free / 1024)) are"
    [ "$free" -ge "$must" ] || {
        WHY="not enough room, $((must / 1024)) MB must be free and there are $((free / 1024))"
        return 1
    }
}
# The download has a time limit: the updater's service has one for everything, and then stops where it is
echo_apt() {
    # shellcheck disable=SC2086
    run env DEBIAN_FRONTEND=noninteractive timeout 480 apt-get install -y -q --no-install-recommends --no-remove -o APT::Keep-Downloaded-Packages=false --download-only $MISSING &&
        run env DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends --no-remove -o APT::Keep-Downloaded-Packages=false $MISSING
}
echo_airplay() { # false: not done, WHY says it
    MISSING=
    for p in $AIRPLAY_PACKAGES; do installed "$p" || MISSING="$MISSING $p"; done
    if [ -n "$MISSING" ]; then
        say "Debian packages for AirPlay:$MISSING"
        if ! ls /var/lib/apt/lists/*_Packages* >/dev/null 2>&1; then
            run apt-get update -q || { WHY="the package lists cannot be downloaded"; return 1; }
        fi
        # shellcheck disable=SC2086
        if ! SIM=$(apt-get -s -q install --no-install-recommends $MISSING 2>&1); then
            [ -z "$DRY" ] || { note "apt cannot install them yet (no package lists?): a real run updates them first"; return 0; }
            printf '%s\n' "$SIM" | tail -n 5 >&2
            WHY="apt cannot install$MISSING"
            return 1
        fi
        if printf '%s\n' "$SIM" | grep -q '^Remv '; then
            WHY="apt would remove $(printf '%s\n' "$SIM" | awk '$1 == "Remv" { printf "%s ", $2 }')for its packages"
            return 1
        fi
        # shellcheck disable=SC2046
        SIZES=$(apt-cache show --no-all-versions $(printf '%s\n' "$SIM" | awk '$1 == "Inst" { print $2 }') |
            awk '/^Installed-Size:/ { i += $2 } /^Size:/ { d += $2 } END { printf "%d %d", i, d / 1024 }')
        note "$(printf '%s\n' "$SIM" | grep -c '^Inst ') packages"
        echo_room "${SIZES% *}" "${SIZES#* }" || return 1
        if ! echo_apt; then
            warn "apt did not install them: again, with new package lists"
            dpkg_repair
            if ! { run apt-get update -q && echo_apt; }; then
                run apt-get clean
                WHY="apt cannot install$MISSING"
                return 1
            fi
        fi
    fi
    [ -z "$DRY" ] || return 0
    LACK=
    for p in $AIRPLAY_PLUGINS; do [ -e "$ARCH_LIBS/gstreamer-1.0/$p" ] || LACK="$LACK $p"; done
    LACK="$LACK$(ldd "$PREFIX/airplay/uxplay" 2>/dev/null | awk '/not found/ { printf " %s", $1 }')"
    [ -z "$LACK" ] || { WHY="missing after the installation:$LACK"; return 1; }
}
AIRPLAY_FAILED=
if [ "$DEVICE" = echo ] && [ "$AIRPLAY" = yes ] && ! echo_airplay; then
    AIRPLAY=no AIRPLAY_FAILED=1
    warn "no AirPlay: $WHY. The rest is installed; the next update tries again, or install.sh --airplay"
fi

# ---------------------------------------------------------------- configuration files
toml_bool() { [ "$1" = yes ] && echo true || echo false; }
# fill TEMPLATE DEST OWNER-GROUP [EXTRA]: EXTRA, the device's own values, goes after the template
fill() {
    if [ -e "$2" ]; then
        run cp -p "$2" "$2.prev"
    fi
    if [ -n "$DRY" ]; then
        printf '    + write %s (language %s, name "%s", url "%s", reflexes %s, web %s, airplay %s)\n' \
            "$2" "${LANGUAGE:-unset}" "$DEVICE_NAME" "${HA_URL:-unset}" "$(toml_bool "$REFLEXES")" "$(toml_bool "${WEB:-no}")" "$(toml_bool "${AIRPLAY:-no}")"
        [ -z "${4:-}" ] || printf '    + with the values of %s\n' "${4##*/}"
        return
    fi
    # Home Assistant's address, when it is an IPv4 literal, may connect before the QR link too (a
    # Wyoming integration added by hand)
    host=${HA_URL#*://}
    host=${host%%[:/]*}
    allowed=
    printf '%s' "$host" | grep -Eq '^[0-9]{1,3}(\.[0-9]{1,3}){3}$' && allowed="\"$host\""
    lang_set='' url_set=''
    [ -n "$LANGUAGE" ] || lang_set='#'
    [ -n "$HA_URL" ] || url_set='#'
    # The Echo Show 5's says that there is no mirroring; not when its packages did not go in, so that the next
    # installation finds AirPlay not chosen yet (airplay_state)
    airplay_video='/^@AIRPLAY_VIDEO@$/d'
    [ "$DEVICE" != echo ] || [ -n "$AIRPLAY_FAILED" ] ||
        airplay_video='s|^@AIRPLAY_VIDEO@$|# No screen mirroring on the Echo Show 5: music only\nvideo = false|'
    sed -e "s|@ALLOWED@|$allowed|g" -e "s|@LANG_SET@|$lang_set|g" -e "s|@URL_SET@|$url_set|g" \
        -e "s|@LANGUAGE@|${LANGUAGE:-en}|g" -e "s|@HA_URL@|${HA_URL:-http://192.0.2.10:8123}|g" \
        -e "s|@NAME@|$DEVICE_NAME|g" \
        -e "s|@REFLEXES@|$(toml_bool "$REFLEXES")|g" -e "s|@WEB@|$(toml_bool "${WEB:-no}")|g" \
        -e "s|@AIRPLAY@|$(toml_bool "${AIRPLAY:-no}")|g" -e "$airplay_video" "$1" >"$2.new"
    [ -z "${4:-}" ] || { echo; grep -v '^# SPDX-' "$4"; } >>"$2.new"
    chown "root:$3" "$2.new"
    chmod 0640 "$2.new"
    mv -f "$2.new" "$2"
}
say "configuration in $ETC"
run install -d -m 0755 "$ETC"
if [ "$CONFIG_MODE" = new ]; then
    DEVICE_TOML=
    [ "$DEVICE" = echo ] && DEVICE_TOML=$HERE/packaging/echo-show-5.toml
    fill "$HERE/packaging/home-companion.toml.in" "$ETC/home-companion.toml" home-companion "$DEVICE_TOML"
    if [ ! -e "$ETC/brain.toml" ] || [ "$CONFIG_EXISTS" = yes ]; then
        fill "$HERE/packaging/brain.toml.in" "$ETC/brain.toml" home-companion-brain
    fi
else
    note "kept $ETC/home-companion.toml"
    if [ "$DEVICE" = echo ] && [ -z "$AIRPLAY_FAILED" ]; then
        case "$AIRPLAY_STATE $AIRPLAY" in
        "never yes" | "off yes") airplay_set true ;;
        "never no" | "on no") airplay_set false ;;
        esac
    fi
    if [ -e "$ETC/brain.toml" ]; then
        note "kept $ETC/brain.toml"
    else
        LANGUAGE=$(sed -n 's/^language *= *"\(.*\)"/\1/p' "$ETC/home-companion.toml" | head -n 1)
        HA_URL=$(sed -n 's/^url *= *"\(.*\)"/\1/p' "$ETC/home-companion.toml" | head -n 1)
        fill "$HERE/packaging/brain.toml.in" "$ETC/brain.toml" home-companion-brain
    fi
fi

# ---------------------------------------------------------------- libraries check
for b in home-companion home-companion-brain home-companion-reflex home-companion-panel airplay/uxplay; do
    [ "$b" = airplay/uxplay ] && [ "$AIRPLAY" != yes ] && continue
    f=$PREFIX/$b
    [ -e "$f" ] || f=$HERE/opt/$b
    if LD_LIBRARY_PATH=$PREFIX/lib:$HERE/opt/lib ldd "$f" 2>/dev/null | grep -q 'not found'; then
        warn "$b: missing libraries: $(LD_LIBRARY_PATH=$PREFIX/lib:$HERE/opt/lib ldd "$f" | awk '/not found/ {print $1}' | tr '\n' ' ')"
    fi
done

# ---------------------------------------------------------------- start
# Run by the updater, which wrote so less than its service's 30 minutes ago; or by hand, maybe from a bundle it left
BY_UPDATER=
if [ -z "$DRY" ] && [ -f "$UPDATE_STATUS" ]; then
    case "$HERE" in "$UPDATE_WORK"/*)
        at=$(sed -n 's/^at=\([0-9]\{1,\}\)$/\1/p' "$UPDATE_STATUS")
        if grep -qx 'phase=installing' "$UPDATE_STATUS" && [ $(($(date +%s) - ${at:-0})) -lt 1800 ]; then
            BY_UPDATER=1
        fi ;;
    esac
    # An update that was cut short, and that this installation puts right: the screen must not wait for its end
    if [ -z "$BY_UPDATER" ] && ! grep -qxE 'phase=(done|failed|rolled-back)' "$UPDATE_STATUS"; then
        rm -f "$UPDATE_STATUS"
    fi
fi
UNITS_ON="home-companion.service home-companion-brain.service"
[ "$WEB_AVAILABLE" = yes ] && UNITS_ON="$UNITS_ON home-companion-web.service"
# shellcheck disable=SC2086
run systemctl enable $UNITS_ON
run systemctl enable --now home-companion-update.path
# the browser panel: systemd listens, the panel starts at the first connection (off on the screen
# until the user switches it on)
run systemctl enable --now home-companion-panel.socket
# before the body starts: it finds the speaker, the microphones and the button as they stay
[ "$DEVICE" = echo ] && mute_button program
# a panel already running (an upgrade) takes the new binary and unit at its next start
run systemctl try-restart home-companion-panel.service
if [ -n "$DRY" ] || systemctl -q is-active home-companion.service; then
    # Installing for the updater (Settings -> Updates): the screen counts the seconds down before the
    # restart, which would look like a crash (crates/home-companion/src/update.rs, restart_in).
    if [ -n "$BY_UPDATER" ]; then
        sed -e 's/^left=.*/left=5/' -e "s/^at=.*/at=$(date +%s)/" "$UPDATE_STATUS" >"$UPDATE_STATUS.tmp" &&
            chown home-companion:home-companion "$UPDATE_STATUS.tmp" &&
            mv -f "$UPDATE_STATUS.tmp" "$UPDATE_STATUS" && sleep 5
    fi
    say "restarting the services"
    # home-companion-web is PartOf home-companion: it restarts with it
    run systemctl restart home-companion.service home-companion-brain.service
else
    say "starting the services"
    run systemctl start home-companion.service home-companion-brain.service
fi

# ---------------------------------------------------------------- next steps
IP=$(ip -4 -o route get 192.0.2.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p')
cat <<EOF

home-companion $BUNDLE_VERSION is $( [ -n "$DRY" ] && echo "ready to be installed (dry run)" || echo installed).

Next:
  1. On the device's screen: More -> Settings -> Home Assistant shows a QR code. Open it with a phone logged in
     to Home Assistant and confirm: the device links itself and sets up the rest in Home Assistant
     (the Wyoming satellite, its tools over MCP, the conversation agent, the voice pipeline), then
     shows what it did. By hand instead: Settings -> Devices & services -> Add integration ->
     Wyoming Protocol, host ${IP:-<device address>}, port 10700.
  2. Say "Okay Alfred".

Configuration: $ETC/home-companion.toml (then systemctl restart home-companion)
Log:           journalctl -u home-companion -f
Remove:        $PREFIX/install.sh --uninstall [--purge]
EOF

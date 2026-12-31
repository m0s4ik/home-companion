#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Tests of install.sh, the units, get.sh and the updater on both devices, without a device: in a throwaway
# Debian 13 arm64 container, as root, with the repository at /src (read only will do):
#
#   docker run --rm -v "$PWD:/src:ro" [-v <dir>:/bodies:ro] debian:13 /src/packaging/tests/install.sh [/bodies]
#   docker run --rm -v "$PWD:/src:ro" -v <dir>:/release:ro debian:13 /src/packaging/tests/install.sh /release/<bundle>.tar.gz
#
# <dir>: home-companion and home-companion-software built for arm64 (the CI's artifact): then the body's
# libraries and the configuration written for the Echo Show 5 are checked too, else stand-ins are installed.
# <bundle>: a finished one of this version (tools/release/build-bundle.sh): that one is installed, no stand-in at all.
# It installs for real, with systemctl, udevadm and the downloads replaced: never run it on a real system.
set -eu

SRC=$(cd "$(dirname "$0")/../.." && pwd)
BODIES=${1:-}
BUNDLE=
case "$BODIES" in *.tar.gz) BUNDLE=$BODIES BODIES= ;; esac
[ "$(id -u)" = 0 ] || { echo "run it as root in a container" >&2; exit 2; }
{ [ -e /.dockerenv ] || [ -e /run/.containerenv ]; } || { echo "only in a container: it changes the system" >&2; exit 2; }
[ "$(dpkg --print-architecture)" = arm64 ] || { echo "an arm64 container is needed" >&2; exit 2; }

T=$(mktemp -d)
LOG=$T/calls
OUT=$T/out
FAILED=0
CASE=
UNITS=/etc/systemd/system
OPT=/opt/home-companion
TOML=/etc/home-companion/home-companion.toml
ECHO_AUDIO=/etc/default/echoshow-audio
ok() { echo "ok    $CASE: $1"; }
bad() { echo "FAIL  $CASE: $1"; FAILED=$((FAILED + 1)); }
# is "what" COMMAND...: the command succeeds; isnt: it fails
is() { w=$1; shift; if "$@" >/dev/null 2>&1; then ok "$w"; else bad "$w"; fi; }
isnt() { w=$1; shift; if "$@" >/dev/null 2>&1; then bad "$w"; else ok "$w"; fi; }
says() { is "says \"$1\"" grep -qF -- "$1" "$OUT"; }
says_not() { isnt "does not say \"$1\"" grep -qF -- "$1" "$OUT"; }
# passes|stops COMMAND...: its output in $OUT
passes() { : >"$LOG"; if "$@" >"$OUT" 2>&1 </dev/null; then ok "exit 0"; else bad "exit $?"; tail -n 15 "$OUT"; fi; }
stops() { : >"$LOG"; if "$@" >"$OUT" 2>&1 </dev/null; then bad "exit 0, a stop was due"; else ok "stops"; fi; }

# ---------------------------------------------------------------- the container as a device
echo "== packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -q >/dev/null
apt-get install -y -q --no-install-recommends systemd curl ca-certificates >/dev/null 2>&1
mkdir -p /run/systemd/system /etc/nftables.d /etc/udev/rules.d "$T/bin"
cp /etc/os-release "$T/os-release"
device() { # VARIANT_ID or ""
    rm -f /etc/os-release
    cp "$T/os-release" /etc/os-release
    [ -z "$1" ] || echo "VARIANT_ID=$1" >>/etc/os-release
}
mesa() { # yes|no: a stand-in for thinksmart-view-debian's mesa-freedreno
    if [ "$1" = no ]; then
        dpkg --purge mesa-freedreno >/dev/null 2>&1 || true
        return
    fi
    if [ ! -f "$T/mesa.deb" ]; then
        mkdir -p "$T/mesa/DEBIAN" "$T/mesa/usr/lib/aarch64-linux-gnu"
        printf 'Package: mesa-freedreno\nVersion: 26.3.0-2\nArchitecture: arm64\nMaintainer: test <test@example.org>\nDescription: stand-in\n' >"$T/mesa/DEBIAN/control"
        ln -s libm.so.6 "$T/mesa/usr/lib/aarch64-linux-gnu/libgbm.so.1"
        dpkg-deb --root-owner-group --build "$T/mesa" "$T/mesa.deb" >/dev/null
    fi
    dpkg -i "$T/mesa.deb" >/dev/null 2>&1
}
cat >"$T/bin/systemctl" <<SHIM
#!/bin/sh
echo "systemctl \$*" >>"$LOG"
case "\$*" in
"restart home-companion.service home-companion-brain.service")
    cp /var/lib/home-companion/update/status "$T/status-at-restart" 2>/dev/null || : ;;
*is-active*) [ -e "$T/active" ] ;;
*NRestarts*) # one more at every question while the body does not stay up
    [ ! -e "$T/restarting" ] || echo x >>"$T/restarting"
    cat "$T/restarting" 2>/dev/null | wc -l ;;
esac
SHIM
printf '#!/bin/sh\necho "udevadm $*" >>"%s"\n' "$LOG" >"$T/bin/udevadm"
chmod +x "$T/bin/systemctl" "$T/bin/udevadm"

# ---------------------------------------------------------------- a bundle
VERSION=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$SRC/crates/home-companion/Cargo.toml" | head -n 1)
NAME=home-companion-$VERSION-arm64
B=$T/$NAME
if [ -n "$BUNDLE" ]; then
    tar -C "$T" -xzf "$BUNDLE"
    grep -qx "version=$VERSION" "$B/VERSION" || { echo "$BUNDLE is not version $VERSION" >&2; exit 2; }
    BODIES=$B/opt
else
    mkdir -p "$B/opt/lib" "$B/opt/airplay" "$B/opt/icons" "$B/tools"
    for b in home-companion home-companion-software home-companion-brain home-companion-reflex home-companion-panel home-companion-web airplay/uxplay lib/libvosk.so; do
        install -m 0755 /bin/true "$B/opt/$b"
        echo "$b" >>"$B/opt/$b" # told apart by cmp
    done
    if [ -n "$BODIES" ]; then
        install -m 0755 "$BODIES/home-companion" "$BODIES/home-companion-software" "$B/opt/"
    fi
    echo '{}' >"$B/opt/icons/mdi.json"
    cp -R "$SRC/characters" "$SRC/locales" "$SRC/sounds" "$SRC/fonts" "$B/opt/"
    cp -R "$SRC/packaging" "$B/packaging"
    cp "$SRC/packaging/install.sh" "$B/install.sh"
    chmod +x "$B/install.sh"
    cp "$SRC/tools/slim-vosk-model.py" "$B/tools/"
    echo "version=$VERSION" >"$B/VERSION"
fi
CASE="build-bundle.sh"
# a stand-in has the whole of packaging/, the real one what build-bundle.sh lists
grep -oE 'packaging/[A-Za-z0-9._-]+' "$SRC/tools/release/build-bundle.sh" | sort -u >"$T/listed"
grep -oE 'HERE/packaging/[A-Za-z0-9._-]+' "$SRC/packaging/install.sh" | sed 's/^HERE.//' | sort -u >"$T/wanted"
while read -r f; do
    is "$f, which install.sh wants, is in the bundle" grep -qxF "$f" "$T/listed"
done <"$T/wanted"
CLEAN_PATH=$PATH
export PATH="$T/bin:$PATH"
I=$B/install.sh

# ---------------------------------------------------------------- which device
untouched() {
    isnt "nothing installed" test -e "$OPT"
    isnt "no configuration" test -e /etc/home-companion
    isnt "no user" getent passwd home-companion
    isnt "no change asked to systemd" grep -vqE 'is-active' "$LOG"
}
printf 'SPEAKER=on\n# MUTE_BUTTON says what a press does\nMUTE_BUTTON=power\n' >"$ECHO_AUDIO"
cp "$ECHO_AUDIO" "$T/echoshow-audio"

CASE="dry run, Echo Show 5"
device echo-show-5
passes "$I" --dry-run --yes
says "Debian 13 arm64, Echo Show 5"
says "opt/home-companion-software $OPT/home-companion.new"
says "echo-show-5.toml"
says "home-companion.service.d/echoshow.conf"
says "MUTE_BUTTON=program"
says "web false, airplay true"
says "opt/airplay/uxplay"
says "AirPlay: on, music only"
says "Debian packages for AirPlay: gstreamer1.0-plugins-base gstreamer1.0-libav"
says_not "plugins-bad"
says_not "plugins-good"
says_not "backlight.rules"
says_not "home-companion-web"
says_not "libdrm2"
untouched
is "the mute button's file is as it was" cmp "$ECHO_AUDIO" "$T/echoshow-audio"

CASE="dry run, Echo Show 5 of the 2nd generation"
device echo-show-5-gen2
passes "$I" --dry-run --yes
says "opt/home-companion-software $OPT/home-companion.new"
says "echo-show-5.toml"
says "home-companion.service.d/echoshow.conf"
untouched
device echo-show-5

CASE="Echo Show 5, --web"
stops "$I" --yes --web
says "--web: the Echo Show 5 has no"
untouched

CASE="dry run, Echo Show 5, --no-airplay"
passes "$I" --dry-run --yes --no-airplay
says "web false, airplay false"
says_not "gstreamer"
untouched

CASE="no VARIANT_ID, no mesa-freedreno"
device ""
stops "$I" --yes
says "mesa-freedreno is not installed"
untouched

CASE="unknown device"
device some-other-tablet
stops "$I" --yes
says "unknown device \"some-other-tablet\""
untouched
stops "$I" --dry-run --yes
says "unknown device"

mesa yes
CASE="unknown device with mesa-freedreno"
stops "$I" --yes
says "unknown device \"some-other-tablet\""
untouched

for v in "" thinksmart-view; do
    CASE="dry run, ThinkSmart View (VARIANT_ID ${v:-absent})"
    device "$v"
    passes "$I" --dry-run --yes
    says "mesa-freedreno 26.3.0-2"
    says "opt/home-companion $OPT/home-companion.new"
    says "opt/airplay/uxplay"
    says "backlight.rules"
    says "libdrm2"
    says " iw"
    says_not "echo"
    says_not "MUTE_BUTTON"
    says_not "home-companion-software"
    untouched
done

# ---------------------------------------------------------------- the ThinkSmart View, installed
CASE="ThinkSmart View, install"
# the package lists are older than the mirror: the first download fails
cat >"$T/bin/apt-get" <<SHIM
#!/bin/sh
echo "apt-get \$*" >>"$LOG"
case "\$*" in *-s\ *) ;; install*) [ -e "$T/apt-failed" ] || { touch "$T/apt-failed"; exit 100; } ;; esac
exec /usr/bin/apt-get "\$@"
SHIM
chmod +x "$T/bin/apt-get"
passes "$I" --yes --no-reflexes
says "again, with new package lists"
is "the second time apt may remove nothing" grep -q 'apt-get install .*--no-remove' "$LOG"
rm "$T/bin/apt-get"
is "the body with the GPU" cmp "$B/opt/home-companion" "$OPT/home-companion"
is "UxPlay" test -x "$OPT/airplay/uxplay"
is "the Japanese font, through its link" test -s /usr/local/share/fonts/home-companion/NotoSansJP-Regular-subset.otf
is "the backlight's rule" test -e /etc/udev/rules.d/99-home-companion-backlight.rules
is "iw installed" test -x /usr/sbin/iw
isnt "no drop-in" test -e "$UNITS/home-companion.service.d"
isnt "no Echo values in the configuration" grep -q 'lcd-backlight' "$TOML"
isnt "nothing said of the video in it" grep -q '^video\|music only' "$TOML"
isnt "no template marks left" grep -q '@[A-Z_]*@' "$TOML"
is "the mute button's file is as it was" cmp "$ECHO_AUDIO" "$T/echoshow-audio"
says "Remove:        $OPT/install.sh --uninstall"
CASE="ThinkSmart View, uninstall with the copy left on the device"
stops "$OPT/install.sh" --yes
says "only --uninstall"
passes "$OPT/install.sh" --uninstall --purge
isnt "no link to the font" test -L /usr/local/share/fonts/home-companion
isnt "users gone" getent passwd home-companion
isnt "programs gone" test -e "$OPT"
isnt "configuration gone" test -e /etc/home-companion
is "the mute button's file is as it was" cmp "$ECHO_AUDIO" "$T/echoshow-audio"

# ---------------------------------------------------------------- the Echo Show 5, installed
mesa no
device echo-show-5
printf '#!/bin/sh\necho "	libmissing.so.9 => not found"\n' >"$T/bin/ldd"
chmod +x "$T/bin/ldd"
CASE="Echo Show 5, a library missing"
stops "$I" --yes --no-reflexes
says "missing libraries: libmissing.so.9"
isnt "nothing installed" test -e "$OPT"
isnt "no user" getent passwd home-companion
rm "$T/bin/ldd"

# what [airplay] says: "enabled video" of the only such table
airplay() {
    awk '/^\[/ { s = $0; n += s == "[airplay]" } s == "[airplay]" && sub(/^enabled = /, "") { e = $0 }
        s == "[airplay]" && sub(/^video = /, "") { v = $0 } END { print n, e, v }' "$TOML"
}
# airplay_is "what" "TABLES ENABLED VIDEO"
airplay_is() { is "$1" [ "$(airplay)" = "$2" ]; }
room() { # KiB free, or "" for what there really is
    rm -f "$T/bin/df"
    [ -n "$1" ] || return 0
    printf '#!/bin/sh\necho "Filesystem 1024-blocks Used Available Capacity Mounted on"\necho "/dev/x 9 9 %s 9%% /"\n' "$1" >"$T/bin/df"
    chmod +x "$T/bin/df"
}
# apt-get's calls in the log; with $T/no-network there nothing can be downloaded
cat >"$T/bin/apt-get" <<SHIM
#!/bin/sh
echo "apt-get \$*" >>"$LOG"
case "\$*" in *-s\ *) ;; *) [ ! -e "$T/no-network" ] || exit 100 ;; esac
case "\$*" in *download-only*) cp "$OPT/VERSION" "$T/version-at-download" 2>/dev/null || : ;; esac
exec /usr/bin/apt-get "\$@"
SHIM
printf '#!/bin/sh\necho "rm $*" >>"%s"\nexec /bin/rm "$@"\n' "$T/removed" >"$T/bin/rm"
chmod +x "$T/bin/apt-get" "$T/bin/rm"

CASE="Echo Show 5, install without room for AirPlay"
room 200000
passes "$I" --yes --no-reflexes
says "no AirPlay: not enough room"
isnt "no package of it" grep -q 'apt-get install .*gstreamer' "$LOG"
is "the rest is there" test -x "$OPT/home-companion"
airplay_is "off, not as a choice" "1 false "
CASE="Echo Show 5, install without the network for AirPlay"
room ""
touch "$T/no-network"
passes "$I" --yes --no-reflexes
rm "$T/no-network"
says "no AirPlay: apt cannot install"
airplay_is "off, not as a choice" "1 false "
passes "$I" --uninstall --purge

CASE="Echo Show 5, install"
# a drop-in made by hand, as before this installer knew the device: replaced
mkdir -p "$UNITS/home-companion.service.d"
echo '# by hand' >"$UNITS/home-companion.service.d/echoshow.conf"
passes "$I" --yes --no-reflexes
is "the body without the GPU" cmp "$B/opt/home-companion-software" "$OPT/home-companion"
is "UxPlay" cmp "$B/opt/airplay/uxplay" "$OPT/airplay/uxplay"
airplay_is "AirPlay on, without the video" "1 true false"
for p in libgstapp.so libgstlibav.so libgstaudioconvert.so libgstaudioresample.so libgstvolume.so; do
    is "$p" test -e "/usr/lib/aarch64-linux-gnu/gstreamer-1.0/$p"
done
for p in gstreamer1.0-plugins-bad libgstreamer-plugins-bad1.0-0 gstreamer1.0-plugins-good mesa-libgallium libgl1-mesa-dri libgbm1 libllvm19; do
    isnt "no $p" sh -c "dpkg-query -W -f='\${Status}' $p | grep 'ok installed'"
done
isnt "-bad never asked for" grep -q 'plugins-bad' "$LOG"
isnt "no web helper" test -e "$OPT/home-companion-web"
isnt "no web unit" test -e "$UNITS/home-companion-web.service"
isnt "no web user" getent passwd home-companion-web
isnt "no backlight rule" test -e /etc/udev/rules.d/99-home-companion-backlight.rules
is "the drop-in" cmp "$SRC/packaging/echo-show-5.service.conf" "$UNITS/home-companion.service.d/echoshow.conf"
is "the updater's units" test -e "$UNITS/home-companion-update.path"
is "the mute button for the program" grep -qx 'MUTE_BUTTON=program' "$ECHO_AUDIO"
is "the rest of that file as it was" sh -c "sed 's/^MUTE_BUTTON=.*/MUTE_BUTTON=power/' $ECHO_AUDIO | cmp - $T/echoshow-audio"
is "echoshow-audio restarted before the body starts" awk '/restart echoshow-audio/ { a = NR } / start home-companion.service/ { b = NR } END { exit !(a && b && a < b) }' "$LOG"
is "the Echo's values" grep -q '^backlight = "/sys/class/leds/lcd-backlight"' "$TOML"
isnt "no template marks left" grep -q '@[A-Z_]*@' "$TOML"
is "owned root:home-companion, 640" sh -c "[ \"\$(stat -c %U:%G:%a $TOML)\" = root:home-companion:640 ]"
if [ -n "$BODIES" ]; then
    isnt "every library of the body is there" sh -c "ldd $OPT/home-companion | grep 'not found'"
    isnt "without libgbm" sh -c "ldconfig -p | grep libgbm"
    is "the body with the GPU would not start here" sh -c "ldd $B/opt/home-companion | grep 'libgbm.so.1 => not found'"
    "$OPT/home-companion" --config "$TOML" --print-config >"$T/config" 2>"$T/config.err" || { bad "--print-config"; cat "$T/config.err"; }
    # section.key = value, as the body read them
    awk '/^\[/ { s = $0; gsub(/[][]/, "", s); next } / = / { print s "." $0 }' "$T/config" >"$T/flat"
    for l in 'audio.playback_device = "hw:0,23"' 'audio.capture_device = "microphones"' 'audio.capture_channels = 1' \
        'audio.volume = 0.3' 'audio.volume_control = ""' 'audio.keep_open = false' 'audio.record.enabled = false' \
        'ui.renderer = "software"' 'ui.rotation = "90"' 'screen.backlight = "/sys/class/leds/lcd-backlight"' \
        'screen.idle_brightness = 110' 'screen.active_brightness = 180' 'screen.night_brightness = 10' \
        'screen.night_active_brightness = 40' 'screen.auto_brightness = false' 'screen.accelerometer = ""' \
        'web.enabled = false' 'airplay.enabled = true' 'airplay.video = false' 'reflexes.enabled = false' 'update.check = true'; do
        is "read by the body: $l" grep -qxF -- "$l" "$T/flat"
    done
else
    echo "      no bodies given: the libraries and the configuration are not checked"
fi

CASE="Echo Show 5, again"
sed -i 's/^\[update\]$/[update]\ncheck = false/' "$TOML"
cp "$TOML" "$T/toml"
passes "$I" --yes --no-reflexes
is "the configuration kept" cmp "$TOML" "$T/toml"
says "does not look for new versions by itself"
isnt "echoshow-audio not restarted: nothing changed" grep -q 'echoshow-audio' "$LOG"
isnt "nothing downloaded again" grep -q 'apt-get install' "$LOG"

# ---------------------------------------------------------------- AirPlay in a configuration from before
# as the installer wrote it when the Echo Show 5 had no AirPlay, with a line of the user's
before() {
    sed '/^\[airplay\]/,/^$/ { s/^enabled = .*/enabled = false/; /^video/d; /^# No screen/d; }' "$T/toml" >"$TOML"
    echo '# a line of mine' >>"$TOML"
    cp "$TOML" "$T/before.toml"
}
only_airplay() { # the file as it was, but for our mark and `enabled` of [airplay]
    sed '/^# Set by install.sh when/d' "$TOML" | sed '/^\[airplay\]/,/^$/ s/^enabled = .*/enabled = false/' | cmp - "$T/before.toml"
}
CASE="Echo Show 5, AirPlay in a configuration from before"
before
passes "$I" --yes --no-reflexes
airplay_is "on" "1 true "
is "the rest as it was" only_airplay
is "owned root:home-companion, 640" sh -c "[ \"\$(stat -c %U:%G:%a $TOML)\" = root:home-companion:640 ]"
if [ -n "$BODIES" ]; then is "read by the body" "$OPT/home-companion" --config "$TOML" --print-config; fi
CASE="Echo Show 5, AirPlay switched off by hand after that"
sed -i '/^\[airplay\]/,/^$/ s/^enabled = true/enabled = false/' "$TOML"
passes "$I" --yes --no-reflexes
airplay_is "stays off" "1 false "
passes "$I" --yes --no-reflexes --airplay
airplay_is "on with --airplay" "1 true "
CASE="Echo Show 5, AirPlay in a configuration from before, --no-airplay"
before
passes "$I" --yes --no-reflexes --no-airplay
airplay_is "off" "1 false "
passes "$I" --yes --no-reflexes
airplay_is "and it stays off" "1 false "
CASE="Echo Show 5, a [airplay] the user has written in"
before
sed -i 's/^\[airplay\]$/[airplay]\nname = "Mine"/' "$TOML"
cp "$TOML" "$T/before.toml"
passes "$I" --yes --no-reflexes
is "left alone" cmp "$TOML" "$T/before.toml"
says "AirPlay: off, as in the configuration"
CASE="Echo Show 5, a configuration without [airplay]"
before
sed -i '/^\[airplay\]/,/^$/d' "$TOML"
passes "$I" --yes --no-reflexes
airplay_is "on" "1 true "
CASE="Echo Show 5, a new configuration with --no-airplay"
passes "$I" --yes --no-reflexes --new-config --no-airplay
airplay_is "off" "1 false false"
passes "$I" --yes --no-reflexes
airplay_is "and it stays off" "1 false false"
cp "$T/toml" "$TOML"

# ---------------------------------------------------------------- the units
CASE="units"
verify() { PATH=$CLEAN_PATH systemd-analyze verify "$UNITS/home-companion.service"; }
# only what is said of our unit counts: the container has not the units it comes after
passes verify
isnt "with the drop-in, nothing to say" grep -q 'home-companion' "$OUT"
mv "$UNITS/home-companion.service.d" "$T/dropin"
passes verify
isnt "without it, nothing to say" grep -q 'home-companion' "$OUT"
mv "$T/dropin" "$UNITS/home-companion.service.d"
# The light sensor's line, with /sys and /dev moved to a directory of ours
line=$(sed -n "s/^ExecStartPre=-+\/bin\/sh -c '\(.*vcnl4000.*\)'\$/\1/p" "$SRC/packaging/home-companion.service")
is "the light sensor's line found" test -n "$line"
sensor() { sh -c "$(printf '%s' "$line" | sed "s#/sys/bus/iio/devices#$T/iio#; s#\"/dev/#\"$T/dev/#g")"; }
modes() { stat -c '%n %U:%G %a' "$T/dev" "$T"/dev/*; }
mkdir -p "$T/dev" "$T/iio"
: >"$T/dev/i2c-3"
chmod 755 "$T/dev"
chmod 600 "$T/dev/i2c-3"
modes >"$T/before"
passes sensor
modes >"$T/after"
is "without the sensor /dev is unchanged" cmp "$T/before" "$T/after"
mkdir -p "$T/sys/i2c-3/3-0051/iio:device0"
echo vcnl4000 >"$T/sys/i2c-3/3-0051/iio:device0/name"
ln -s "$T/sys/i2c-3/3-0051/iio:device0" "$T/iio/iio:device0"
passes sensor
is "with it, its bus is the group's" sh -c "[ \"\$(stat -c %G:%a $T/dev/i2c-3)\" = home-companion:660 ]"
is "and /dev is not" sh -c "[ \"\$(stat -c %G:%a $T/dev)\" = root:755 ]"

# ---------------------------------------------------------------- the updater and get.sh, GitHub replaced
mkdir -p "$T/github"
(cd "$T" && tar -czf "github/$NAME.tar.gz" "$NAME" && cd github && sha256sum "$NAME.tar.gz" >SHA256SUMS)
cat >"$T/bin/curl" <<SHIM
#!/bin/sh
echo "curl \$*" >>"$LOG"
out= url= head= effective=
while [ \$# -gt 0 ]; do
    case "\$1" in
    -o) out=\$2; shift ;;
    -w) effective=1; shift ;;
    --max-time | --retry) shift ;;
    -*I*) head=1 ;;
    http*) url=\$1 ;;
    esac
    shift
done
case "\$url" in
*/releases/latest) [ -z "\$effective" ] || echo "https://github.com/m0s4ik/home-companion/releases/tag/\$(cat "$T/latest")"; exit 0 ;;
https://github.com/m0s4ik/home-companion/releases/download/v$VERSION/*) f=$T/github/\${url##*/} ;;
*) exit 22 ;;
esac
[ -f "\$f" ] || exit 22
if [ -n "\$head" ]; then echo "content-length: \$(stat -c %s "\$f")"; else cp "\$f" "\$out"; fi
SHIM
chmod +x "$T/bin/curl"
echo "v$VERSION" >"$T/latest"
SHA=$(cut -d' ' -f1 "$T/github/SHA256SUMS")
sed 's/^SETTLE=.*/SETTLE=2/' "$SRC/packaging/home-companion-update.sh" >"$T/update.sh"
update() {
    # the speech models are there already: nothing to download
    for l in de en it nl; do
        mkdir -p "$OPT/reflex/$l/graph" "$OPT/reflex/$l/am"
        touch "$OPT/reflex/$l/graph/words.txt" "$OPT/reflex/$l/am/final.mdl"
    done
    echo "v$VERSION $SHA" >/var/lib/home-companion/update/request
    sh "$T/update.sh"
}
phase() { grep -qx "phase=$1" /var/lib/home-companion/update/status; }
touch "$T/active"
CASE="Echo Show 5, update from the screen"
echo "version=0.0.1" >"$OPT/VERSION"
passes update
is "done" phase "done"
is "the screen told of the restart before it" grep -qx "left=5" "$T/status-at-restart"
is "while installing" grep -qx "phase=installing" "$T/status-at-restart"
is "the new version" grep -qx "version=$VERSION" "$OPT/VERSION"
is "the configuration kept" cmp "$TOML" "$T/toml"
CASE="Echo Show 5, update from the screen, AirPlay in a configuration from before, no room"
before
apt-get remove -y -q gstreamer1.0-libav >/dev/null 2>&1
room 20000
passes update
is "done" phase "done"
is "said in its log" grep -q 'no AirPlay: not enough room' /var/lib/home-companion/update/install.log
is "the configuration not touched" cmp "$TOML" "$T/before.toml"
CASE="Echo Show 5, update from the screen, AirPlay in a configuration from before"
room ""
# as the updater before this one does: the archive is still there while the packages go in
# and the version kept, and put back, is a whole copy
# shellcheck disable=SC2016
sed -e '/^rm .*some 130 MB/d' -e 's/cp -al/cp -a/' -e 's/mv "\$KEEP\/opt"/cp -a "$KEEP\/opt"/' \
    -e 's/rm -rf "\$WORK" "\$OPT.new"/rm -rf "$OPT.new"/' "$T/update.sh" >"$T/update-older.sh"
is "(the updater of a version before)" [ "$(diff "$T/update.sh" "$T/update-older.sh" | grep -c '^<')" = 4 ]
cp "$T/update.sh" "$T/update-now.sh"
cp "$T/update-older.sh" "$T/update.sh"
mkdir -p "$OPT/reflex/it/graph"
fallocate -l 150M "$OPT/reflex/it/graph/model"
echo "version=0.0.1" >"$OPT/VERSION"
# INSTALLED DOWNLOAD NEEDED, in MB, as it says them
sizes() { sed -n 's/^ *\([0-9]*\) MB, \([0-9]*\) MB of download; \([0-9]*\) MB must be free.*/\1 \2 \3/p' "$1"; }
room 20000
passes update
is "done" phase "done"
is "no room: said in its log" grep -q 'no AirPlay: not enough room' /var/lib/home-companion/update/install.log
# shellcheck disable=SC2046
set -- $(sizes /var/lib/home-companion/update/install.log)
is "room for the version before to be put back is left ($3 MB for $1 + 64)" [ "$3" -ge $(($1 + 64 + 150)) ]
room $(($3 * 1024 - 2048))
passes update
is "just under it: no" grep -q 'no AirPlay: not enough room' /var/lib/home-companion/update/install.log
room $((($3 + 1) * 1024))
echo "version=0.0.1" >"$OPT/VERSION"
passes update
is "done" phase "done"
is "its packages came when the new version was all there" grep -qx "version=$VERSION" "$T/version-at-download"
is "the speech models are not kept twice" [ "$(stat -c %h "$OPT/reflex/it/graph/model")" = 2 ]
room ""
rm "$OPT/reflex/it/graph/model"
cp "$T/update-now.sh" "$T/update.sh"
is "its archive removed first" grep -q 'rm -f /var/tmp/home-companion-update/.*tar.gz' "$T/removed"
airplay_is "on" "1 true "
is "the rest as it was" only_airplay
is "its packages" test -e /usr/lib/aarch64-linux-gnu/gstreamer-1.0/libgstlibav.so
CASE="Echo Show 5, AirPlay leaves room for the next update"
before
apt-get remove -y -q gstreamer1.0-libav >/dev/null 2>&1
fallocate -l 300M "$B/opt/more"
room 20000
passes "$I" --yes --no-reflexes
rm "$B/opt/more"
# shellcheck disable=SC2046
set -- $(sizes "$OUT")
is "for a bundle as large as this one, twice ($3 MB)" [ "$3" -ge $(($1 + 64 + 500)) ]
room ""
CASE="Echo Show 5, AirPlay after an installation cut short"
dpkg-query -s base-files >/var/lib/dpkg/updates/0000
passes "$I" --yes --no-reflexes
says "dpkg was interrupted"
airplay_is "on" "1 true "
is "its packages" test -e /usr/lib/aarch64-linux-gnu/gstreamer-1.0/libgstlibav.so
CASE="Echo Show 5, by hand after an update cut short"
stale() { printf 'phase=installing\nstep=installing\nversion=9.9.9\nmessage=\nbytes=0\ntotal=0\nleft=0\nat=%s\n' "$1" >/var/lib/home-companion/update/status; }
rm -f "$T/status-at-restart"
stale "$(($(date +%s) - 60))"
passes "$I" --yes --no-reflexes
isnt "no restart of another version told" test -e "$T/status-at-restart"
isnt "the screen does not wait for that update any more" test -e /var/lib/home-companion/update/status
mkdir -p /var/tmp/home-companion-update
cp -R "$B" /var/tmp/home-companion-update/
stale 1000000000
passes "/var/tmp/home-companion-update/$NAME/install.sh" --yes --no-reflexes
isnt "nor from the bundle it left" test -e "$T/status-at-restart"
isnt "(there)" test -e /var/lib/home-companion/update/status
stale 1000000000
sed -i 's/^phase=.*/phase=done/' /var/lib/home-companion/update/status
passes "$I" --yes --no-reflexes
is "how the last one went stays" phase "done"
rm -rf /var/tmp/home-companion-update
cp "$T/toml" "$TOML"
CASE="Echo Show 5, an update that does not stay up on a full disk"
echo "version=0.0.1" >"$OPT/VERSION"
: >"$T/restarting"
printf '#!/bin/sh\ncase "$*" in *previous/opt\\ */opt/home-companion.new) exit 1 ;; esac\nexec /bin/cp "$@"\n' >"$T/bin/cp"
chmod +x "$T/bin/cp"
stops update
is "rolled back" phase rolled-back
is "the version before" grep -qx "version=0.0.1" "$OPT/VERSION"
rm "$T/bin/cp"
CASE="Echo Show 5, an update whose version before cannot be put back"
: >"$T/restarting"
printf '#!/bin/sh\ncase "$*" in *previous/opt\\ *) exit 1 ;; esac\nexec /bin/mv "$@"\n' >"$T/bin/mv"
chmod +x "$T/bin/mv"
stops update
rm "$T/bin/mv" "$T/restarting"
is "not called rolled back" phase failed
is "the new one stays, whole" grep -qx "version=$VERSION" "$OPT/VERSION"
CASE="Echo Show 5, an update that fails"
echo "version=0.0.1" >"$OPT/VERSION"
printf '#!/bin/sh\necho "	libmissing.so.9 => not found"\n' >"$T/bin/ldd"
chmod +x "$T/bin/ldd"
stops update
rm "$T/bin/ldd"
is "rolled back" phase rolled-back
is "the version before" grep -qx "version=0.0.1" "$OPT/VERSION"
is "its drop-in too" test -e "$UNITS/home-companion.service.d/echoshow.conf"

CASE="Echo Show 5, uninstall"
passes "$I" --uninstall
isnt "the drop-in gone" test -e "$UNITS/home-companion.service.d"
is "the mute button as the system had it" cmp "$ECHO_AUDIO" "$T/echoshow-audio"
is "echoshow-audio restarted" grep -q 'restart echoshow-audio' "$LOG"
isnt "programs gone" test -e "$OPT"
isnt "the updater's copy of the ones before too" test -e /var/lib/home-companion-update
is "the configuration kept" cmp "$TOML" "$T/toml"
passes "$I" --uninstall --purge
isnt "and gone with --purge" test -e /etc/home-companion
rm "$T/active" "$T/bin/apt-get" "$T/bin/rm"

CASE="ThinkSmart View, update from the screen"
mesa yes
device ""
passes "$I" --yes --no-reflexes
echo "version=0.0.1" >"$OPT/VERSION"
touch "$T/active"
passes update
is "done" phase "done"
is "the body with the GPU" cmp "$B/opt/home-companion" "$OPT/home-companion"
isnt "no drop-in" test -e "$UNITS/home-companion.service.d"

# An older version, told apart in a program, a unit and the lack of the firewall file: back as it was
snapshot() {
    find "$OPT" "$UNITS"/home-companion* /etc/home-companion /etc/nftables.d -printf '%p %y %m %u:%g\n' | sort
    find "$OPT" "$UNITS"/home-companion* /etc/home-companion /etc/nftables.d -type f -exec sha256sum {} + | sort
}
older() {
    echo "version=0.0.1" >"$OPT/VERSION"
    echo older >>"$OPT/home-companion"
    echo '# older' >>"$UNITS/home-companion.service"
    rm -f "$OPT/install.sh" /etc/nftables.d/home-companion.nft
    snapshot >"$T/before"
}
CASE="ThinkSmart View, an update whose install.sh fails late"
older
echo 'include "/etc/nftables.d/*.nft"' >>/etc/nftables.conf # the image's does, Debian's does not
printf '#!/bin/sh\nexit 1\n' >"$T/bin/nft"
chmod +x "$T/bin/nft"
stops update
is "the firewall refused it" grep -q 'the firewall rejects' /var/lib/home-companion/update/install.log
is "rolled back" phase rolled-back
snapshot >"$T/after"
is "everything as it was" cmp "$T/before" "$T/after"
printf '#!/bin/sh\nexit 0\n' >"$T/bin/nft"
CASE="ThinkSmart View, an update that does not stay up"
older
: >"$T/restarting"
stops update
rm "$T/restarting"
is "rolled back" phase rolled-back
is "for that" grep -q 'did not stay up' /var/lib/home-companion/update/status
is "the services restarted" grep -q 'restart home-companion-brain.service home-companion.service' "$LOG"
rm -f /etc/nftables.d/home-companion.nft # the updater leaves a firewall file that was not there: harmless
snapshot >"$T/after"
is "everything as it was" cmp "$T/before" "$T/after"
passes "$I" --uninstall --purge
rm "$T/bin/nft"
sed -i '$d' /etc/nftables.conf

CASE="get.sh, the real install.sh"
G=$SRC/packaging/get.sh
passes sh "$G" --no-reflexes
is "installed" grep -qx "version=$VERSION" "$OPT/VERSION"
REMOVE=$(sed -n 's/^Remove: *\([^ ]*\) .*/\1/p' "$OUT")
passes "$REMOVE" --uninstall --purge
isnt "removed with the command it printed" test -e "$OPT"

CASE="get.sh"
# a bundle whose install.sh only says how it was called
printf '#!/bin/sh\necho "install.sh $*" >>"%s"\n' "$LOG" >"$B/install.sh"
(cd "$T" && tar -czf "github/$NAME.tar.gz" "$NAME" && cd github && sha256sum "$NAME.tar.gz" >SHA256SUMS)
passes sh "$G"
is "the latest release, install.sh --yes" grep -qx "install.sh --yes" "$LOG"
passes sh "$G" --language it --release "v$VERSION" --name "Two Words"
is "that release, the other options to install.sh" grep -qx "install.sh --yes --language it --name Two Words" "$LOG"
# latest, installed: the installed one is newer (a release candidate comes before its release)
mkdir -p "$OPT"
for v in "v1.0.0-rc1 1.0.0" "v1.0.0-rc1 1.0.0-rc2" "v0.9.0 1.0.0-rc1"; do
    echo "${v% *}" >"$T/latest"
    echo "version=${v#* }" >"$OPT/VERSION"
    stops sh "$G"
    says "home-companion ${v#* } is installed, newer than the latest release"
    isnt "nothing downloaded" grep -q 'releases/download' "$LOG"
done
passes sh "$G" --release "v$VERSION"
for v in "v1.0.0 1.0.0-rc1" "v1.0.0 1.0.0"; do
    echo "${v% *}" >"$T/latest"
    echo "version=${v#* }" >"$OPT/VERSION"
    stops sh "$G"
    says "no release v1.0.0" # not in this GitHub: it got as far as the download
done
echo "v$VERSION" >"$T/latest"
echo "version=99.0.0" >"$OPT/VERSION"
passes sh "$G" --uninstall
is "a newer one is removed all the same" grep -qx "install.sh --yes --uninstall" "$LOG"
rm -r "$OPT"
# cut anywhere before its last line, it runs nothing
: >"$LOG"
size=$(($(wc -c <"$G") - $(tail -n 1 "$G" | wc -c)))
cut=100
while [ "$cut" -lt "$size" ]; do
    head -c "$cut" "$G" | sh >/dev/null 2>&1 || true
    cut=$((cut + 100))
done
head -c "$size" "$G" | sh >/dev/null 2>&1 || true
isnt "a download cut in half runs nothing" test -s "$LOG"
stops sh "$G" --release v9.9.9
says "no release v9.9.9"
stops sh "$G" --release "../x"
says "not a release tag"
sed "s/^./0/; s/^../00/" "$T/github/SHA256SUMS" >"$T/sums" && cp "$T/sums" "$T/github/SHA256SUMS"
stops sh "$G"
says "nothing was installed"
isnt "install.sh not run" grep -q '^install.sh' "$LOG"
isnt "nothing left behind" sh -c "ls -d /var/tmp/home-companion-get.*"

echo
if [ "$FAILED" -gt 0 ]; then
    echo "$FAILED failed"
    exit 1
fi
echo "all passed"

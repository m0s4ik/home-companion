#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Renders the golden screenshots: the simulator window under Xvfb at scale 1, every state with
# the fixed sample data of `--state`, into OUT_DIR (default crates/home-companion/out/golden).
# Several at a time (JOBS, default one per core): each takes two seconds of waiting, and has its own X display and
# its own state directory, so that none sees another. Every state is tried even when one fails; then exit 1.
# usage: shoot-golden.sh [OUT_DIR] [TARGET_DIR]
set -eu
if [ "${1:-}" = --one ]; then # --one OUT_DIR TARGET_DIR WORK_DIR STATE DISPLAY, from the xargs below
    out=$2 bin=$3 work=$4/$5 s=$5 display=$6
    mkdir -p "$work"
    sed 's|^state_dir = .*|state_dir = "state"|' crates/home-companion/ci/sim.toml >"$work/sim.toml"
    # "<state>-960x480": the Echo Show's screen, which the simulator's window does not have
    case $s in *-960x480)
        SLINT_SCALE_FACTOR=1 timeout 60 "$bin/home-companion" --renderer headless --size 960x480 \
            --config "$work/sim.toml" --state "${s%-960x480}" --screenshot "$out/$s.png" \
            --exit-after 2 >"$out/$s.log" 2>&1 || {
            echo "shoot-golden: $s failed"; cat "$out/$s.log"; exit 1; }
        echo "shoot-golden: $out/$s.png"
        exit 0 ;;
    esac
    # -a too: a display that is in use already is skipped
    SLINT_SCALE_FACTOR=1 timeout 60 xvfb-run -n "$display" -a -s "-screen 0 1280x800x24" \
        "$bin/home-companion" --simulator --config "$work/sim.toml" --state "$s" \
        --screenshot "$out/$s.png" --exit-after 2 >"$out/$s.log" 2>&1 || {
        echo "shoot-golden: $s failed"; cat "$out/$s.log"; exit 1; }
    echo "shoot-golden: $out/$s.png"
    exit 0
fi
root=$(cd "$(dirname "$0")/../../.." && pwd)
mkdir -p "${1:-$root/crates/home-companion/out/golden}"
out=$(cd "${1:-$root/crates/home-companion/out/golden}" && pwd)
bin=$(cd "${2:-$root/target/release}" && pwd)
cd "$root"
export TZ=UTC
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The Japanese font as the installer sets it (packaging/install.sh), without installing it here
mkdir "$work/fontconfig"
cat >"$work/fontconfig/fonts.conf" <<CONF
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig><include>/etc/fonts/fonts.conf</include><dir>$root/fonts</dir>
<!-- The same pictures everywhere: none of the computer's own fonts with Japanese in them -->
<selectfont><rejectfont><glob>/usr/share/fonts/opentype/*</glob>
<glob>/usr/share/fonts/truetype/fonts-japanese*</glob>
<glob>/usr/share/fonts/truetype/droid/*</glob><glob>/usr/share/fonts/truetype/wqy/*</glob></rejectfont></selectfont></fontconfig>
CONF
export FONTCONFIG_FILE="$work/fontconfig/fonts.conf"
# The states of the small layout (ui/layouts/small), at the size it is drawn for: whether its page is
# ready or still the desk's scaled one. check-golden.py compares those that have a reference.
small="home-960x480 home-bare-960x480 cards-bare-960x480 widget-sounds-bare-960x480 home-look-bare-960x480 home-empty-960x480 cards-960x480 widget-960x480 widget-line-960x480 widget-weather-960x480 widget-quotes-960x480 widget-sensors-960x480 widget-radio-960x480 widget-sounds-960x480 widget-intercom-960x480 widget-shopping-960x480 widget-custom-960x480 home-card-buttons-960x480 camera-card-960x480 mic-off-960x480 night-960x480 starting-960x480 offline-960x480 volume-960x480 cards-quiet-960x480 listening-960x480 thinking-960x480 speaking-960x480 error-960x480 ringing-960x480 ringing-alarm-960x480 ringing-alarm-radio-960x480 sunrise-ringing-960x480 timers-960x480 new-timer-960x480 new-alarm-960x480 new-alarm-radio-960x480 alarm-snoozed-960x480 radio-960x480 radio-timer-960x480 widget-radio-empty-960x480 stations-960x480 news-960x480 news-on-960x480"
display=100
for s in home cards home-bare cards-bare home-look home-look-bare listening thinking speaking error offline audio-down ringing volume altro chat timers settings language screen music setup night starting suspend new-timer new-alarm widget widget-medium widget-line widget-compact widget-weather widget-weather-compact widget-weather-tomorrow widget-weather-line widget-quotes widget-quotes-line widget-cities trends city widget-notes notes scheduled scheduled-all scheduled-end scheduled-sure scheduled-empty scheduled-offline scheduled-not-admin widget-sensors widget-check widget-playing widget-home trends-sensors widgets widget-radio widget-radio-idle widget-radio-line widget-radio-empty widget-radio-empty-line radio stations news news-on more-full widget-sounds sounds widget-intercom widget-intercom-two widget-intercom-many widget-intercom-alone widget-intercom-line intercom intercom-many intercom-incoming intercom-call intercom-message intercom-record far-bell far-bell-asked timers-from-room ringing-from-room settings-panel panel-ask panel-ask-pin panel-blocked settings-panel-remote remote-sign remote-ask settings-player-off settings-player settings-player-servers player-ask player-ask-pin music-assistant music-timer radio-timer poses board board-confirm board-empty board-intro widget-custom widget-custom-line cards-quiet camera-card camera-card-long camera-page-away camera-page-long later-set later-set-card later-missed widget-shopping widget-weather-medium widget-weather-tomorrow-compact board-away board-light board-light-960x480 board-cover board-media board-climate card-pose settings-conversation settings-radio settings-voice memories-off settings-volume settings-advanced settings-advanced-no-suspend settings-ha-check house-ask-pin pin-page pin-wait pin-broken pin-scheduled room-lock room-lock-no-room room-lock-repair room-lock-on room-lock-new to-check home-lost mic-off mic-off-compact mic-off-settings mic-off-night cord-out-20 cord-out-24 cord-out-30 cord-out-33 cord-lit-33 cord-lit-38 ha ha-pick-assistant ha-assistant ha-pick-model ha-pick-model-free ha-restart ha-done ha-fix ha-left first-language updating ringing-alarm ringing-alarm-radio alarm-radio new-alarm-radio alarm-snoozed alarm-skipped alarm-settings good-morning good-morning-read sunrise-start sunrise-early sunrise-middle sunrise-end sunrise-ringing sunrise-ringing-radio camera-card-buttons home-card-buttons home-card-urgent home-card-buttons-locked home-card-asked home-card-failed settings-volume-night agenda agenda-end agenda-empty agenda-offline agenda-confirm agenda-confirm-960x480 home-agenda-notice recipe-ingredients recipe-step recipe-step-timer recipe-step-long recipe-last recipe-step-scroll recipe-finished home-recipe-card altro-recipe $small; do
    display=$((display + 10))
    echo "$s $display"
done >"$work/states"
xargs -L 1 -P "${JOBS:-$(nproc)}" sh crates/home-companion/tools/shoot-golden.sh --one "$out" "$bin" "$work" <"$work/states"

#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
#
# Renders the golden screenshots: the simulator window under Xvfb at scale 1, every state with
# the fixed sample data of `--state`, into OUT_DIR (default crates/home-companion/out/golden).
# usage: shoot-golden.sh [OUT_DIR] [TARGET_DIR]
set -eu
root=$(cd "$(dirname "$0")/../../.." && pwd)
out=${1:-$root/crates/home-companion/out/golden}
bin=${2:-$root/target/release}
mkdir -p "$out"
cd "$root"
export TZ=UTC
for s in home cards listening thinking speaking error offline audio-down ringing volume altro chat timers settings language screen music setup night starting suspend new-timer new-alarm widget widget-medium widget-line widget-compact widget-weather widget-weather-compact widget-weather-tomorrow widget-weather-line widget-quotes widget-quotes-line widget-cities trends city widget-notes notes scheduled scheduled-all scheduled-end scheduled-sure scheduled-empty scheduled-offline scheduled-not-admin widget-sensors widget-check widget-playing widget-home trends-sensors widgets widget-radio widget-radio-idle widget-radio-line widget-radio-empty widget-radio-empty-line radio stations more-widgets more-nine widget-sounds sounds widget-intercom widget-intercom-two widget-intercom-many widget-intercom-alone widget-intercom-line intercom intercom-many intercom-incoming intercom-call intercom-message intercom-record settings-panel panel-ask panel-ask-pin panel-blocked settings-panel-remote remote-sign remote-ask poses board board-confirm board-empty board-intro widget-custom widget-custom-line cards-quiet later-set later-set-card later-missed widget-shopping widget-weather-medium widget-weather-tomorrow-compact board-away card-pose settings-conversation settings-end settings-end-no-suspend house-ask-pin pin-page pin-wait pin-broken pin-scheduled room-lock room-lock-no-room room-lock-repair room-lock-on room-lock-new to-check home-lost mic-off mic-off-compact mic-off-settings mic-off-night cord-out-20 cord-out-24 cord-out-30 cord-out-33 cord-lit-33 cord-lit-38 ha ha-pick-model ha-pick-model-free ha-restart ha-done ha-fix ha-left first-language; do
    SLINT_SCALE_FACTOR=1 timeout 60 xvfb-run -a -s "-screen 0 1280x800x24" \
        "$bin/home-companion" --simulator --config crates/home-companion/ci/sim.toml --state "$s" \
        --screenshot "$out/$s.png" --exit-after 2 >"$out/$s.log" 2>&1 || {
        echo "shoot-golden: $s failed"; cat "$out/$s.log"; exit 1; }
    echo "shoot-golden: $out/$s.png"
done

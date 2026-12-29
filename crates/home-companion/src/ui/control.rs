// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The control center (pulled down from the top of the desk): one tile per thing
//! that can be on or off, what it is doing in one short line. Pure: the screen asks for the tiles
//! with the current state and the words of the locale.

/// One tile as the screen draws it (`ControlRow` in ui/state/control.slint).
#[derive(Debug, Clone, PartialEq)]
pub struct ControlTileView {
    /// Picks the icon: "wifi", "bluetooth", "airplay", "mic", "night", "dnd", "ha".
    pub key: &'static str,
    pub label: String,
    pub status: String,
    pub on: bool,
    /// False: shown greyed, not touchable (no Bluetooth adapter yet).
    pub enabled: bool,
    /// False: it only tells (Wi-Fi: switching it off here would cut Home Assistant).
    pub tappable: bool,
}

/// What the tiles show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ControlState {
    /// The Wi-Fi network joined (None: not connected).
    pub wifi: Option<String>,
    /// None: no Bluetooth on this device (yet); Some(on).
    pub bluetooth: Option<bool>,
    /// None: AirPlay off; Some(""): on and waiting; Some(sender): playing from it.
    pub airplay: Option<String>,
    /// It takes music only, no screen mirroring: said while it waits.
    pub airplay_audio_only: bool,
    pub mic_on: bool,
    /// The switch on the device is on mute: the tile only tells (the switch turns it back on).
    pub mic_switch_off: bool,
    /// Night now, and the hour it starts ("23:00").
    pub night_now: bool,
    pub night_from: String,
    /// Do not disturb: None = off; Some("07:00") = on until then.
    pub dnd: Option<String>,
    /// None: not linked; Some(ok).
    pub ha: Option<bool>,
    /// None: no camera (no tile); else what the camera tile says.
    pub camera: Option<Camera>,
}

/// The camera tile: a tap takes a photo (camera.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Camera {
    Ready,
    /// The lens cover is closed: the tile only tells.
    Covered,
    /// Taking one now.
    Busy,
}

pub fn tiles(s: &ControlState, w: &dyn Fn(&str) -> String) -> Vec<ControlTileView> {
    let tile = |key, label: &str, status: String, on, enabled| ControlTileView {
        key,
        label: w(label),
        status,
        on,
        enabled,
        tappable: key != "wifi",
    };
    let mut v = vec![
        tile(
            "wifi",
            "cc_wifi",
            s.wifi.clone().unwrap_or_else(|| w("cc_not_connected")),
            s.wifi.is_some(),
            true,
        ),
        match s.bluetooth {
            None => tile(
                "bluetooth",
                "cc_bluetooth",
                w("cc_unavailable"),
                false,
                false,
            ),
            Some(on) => tile(
                "bluetooth",
                "cc_bluetooth",
                w(if on { "cc_on" } else { "cc_off" }),
                on,
                true,
            ),
        },
        match &s.airplay {
            None => tile("airplay", "cc_airplay", w("cc_off"), false, true),
            Some(src) if src.is_empty() => tile(
                "airplay",
                "cc_airplay",
                w(if s.airplay_audio_only {
                    "cc_music_only"
                } else {
                    "cc_ready"
                }),
                true,
                true,
            ),
            Some(src) => tile("airplay", "cc_airplay", src.clone(), true, true),
        },
        if s.mic_switch_off {
            ControlTileView {
                tappable: false,
                ..tile("mic", "cc_mic", w("cc_mic_switch"), false, true)
            }
        } else {
            tile(
                "mic",
                "cc_mic",
                w(if s.mic_on { "cc_listening" } else { "cc_off" }),
                s.mic_on,
                true,
            )
        },
        tile(
            "night",
            "cc_night",
            if s.night_now {
                w("cc_on")
            } else {
                w("cc_night_from").replace("{from}", &s.night_from)
            },
            s.night_now,
            true,
        ),
        match &s.dnd {
            None => tile("dnd", "cc_dnd", w("cc_off"), false, true),
            Some(until) => tile(
                "dnd",
                "cc_dnd",
                w("cc_until").replace("{t}", until),
                true,
                true,
            ),
        },
        match s.ha {
            None => tile("ha", "ha_short", w("cc_not_linked"), false, true),
            Some(true) => tile("ha", "ha_short", w("cc_linked"), true, true),
            Some(false) => tile("ha", "ha_short", w("cc_check"), false, true),
        },
    ];
    match s.camera {
        None => {}
        Some(Camera::Ready) => v.push(tile(
            "camera",
            "cc_camera",
            w("cc_camera_take"),
            false,
            true,
        )),
        Some(Camera::Busy) => v.push(ControlTileView {
            tappable: false,
            ..tile("camera", "cc_camera", w("cc_camera_busy"), true, true)
        }),
        Some(Camera::Covered) => v.push(ControlTileView {
            tappable: false,
            ..tile("camera", "cc_camera", w("cc_camera_covered"), false, true)
        }),
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(k: &str) -> String {
        match k {
            "cc_off" => "Spento",
            "cc_on" => "Acceso",
            "cc_ready" => "Pronto",
            "cc_unavailable" => "Non c'è ancora",
            "cc_night_from" => "Dalle {from}",
            "cc_listening" => "In ascolto",
            "cc_linked" => "Collegato",
            "cc_until" => "Fino alle {t}",
            "cc_mic_switch" => "Spento dalla levetta",
            k => k,
        }
        .to_string()
    }

    #[test]
    fn seven_tiles_in_order() {
        let s = ControlState {
            wifi: Some("Casa".into()),
            airplay: Some("iPhone".into()),
            mic_on: true,
            night_from: "23:00".into(),
            ha: Some(true),
            ..Default::default()
        };
        let t = tiles(&s, &w);
        let keys: Vec<&str> = t.iter().map(|t| t.key).collect();
        assert_eq!(
            keys,
            ["wifi", "bluetooth", "airplay", "mic", "night", "dnd", "ha"]
        );
        assert_eq!((t[0].status.as_str(), t[0].on), ("Casa", true));
        assert!(!t[0].tappable && t[2].tappable);
        assert!(!t[1].enabled, "no Bluetooth yet");
        assert_eq!((t[2].status.as_str(), t[2].on), ("iPhone", true));
        assert_eq!(t[4].status, "Dalle 23:00");
        assert_eq!((t[5].status.as_str(), t[5].on), ("Spento", false));
        assert_eq!(t[6].status, "Collegato");
    }

    #[test]
    fn the_camera_tile_comes_last_and_only_with_a_camera() {
        let mut s = ControlState::default();
        assert_eq!(tiles(&s, &w).len(), 7);
        s.camera = Some(Camera::Ready);
        let t = tiles(&s, &w);
        assert_eq!((t.len(), t[7].key, t[7].tappable), (8, "camera", true));
        s.camera = Some(Camera::Covered);
        let t = &tiles(&s, &w)[7];
        assert_eq!(
            (t.status.as_str(), t.tappable),
            ("cc_camera_covered", false)
        );
        s.camera = Some(Camera::Busy);
        assert!(tiles(&s, &w)[7].on);
    }

    #[test]
    fn the_switch_on_mute_makes_the_mic_tile_only_tell() {
        let s = ControlState {
            mic_on: false,
            mic_switch_off: true,
            ..Default::default()
        };
        let t = &tiles(&s, &w)[3];
        assert_eq!(t.key, "mic");
        assert_eq!((t.status.as_str(), t.on), ("Spento dalla levetta", false));
        assert!(t.enabled && !t.tappable);
    }

    #[test]
    fn dnd_until() {
        let s = ControlState {
            dnd: Some("07:00".into()),
            ..Default::default()
        };
        let t = &tiles(&s, &w)[5];
        assert_eq!(
            (t.key, t.status.as_str(), t.on),
            ("dnd", "Fino alle 07:00", true)
        );
    }

    #[test]
    fn airplay_ready_and_off() {
        let mut s = ControlState {
            airplay: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(tiles(&s, &w)[2].status, "Pronto");
        s.airplay = None;
        assert!(!tiles(&s, &w)[2].on);
    }

    #[test]
    fn airplay_without_mirroring_says_music_only() {
        let mut s = ControlState {
            airplay: Some(String::new()),
            airplay_audio_only: true,
            ..Default::default()
        };
        let t = &tiles(&s, &w)[2];
        assert_eq!(
            (t.status.as_str(), t.on, t.tappable),
            ("cc_music_only", true, true)
        );
        s.airplay = Some("iPhone".into());
        assert_eq!(tiles(&s, &w)[2].status, "iPhone");
        s.airplay = None;
        assert_eq!(tiles(&s, &w)[2].status, "Spento");
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

    use super::*;

    #[test]
    fn gate_by_words() {
        let s = SafetyCfg::default();
        assert_eq!(s.classify("accendi la luce in cucina"), Gate::Allow);
        assert_eq!(
            s.classify("chiudi le tapparelle del soggiorno"),
            Gate::Confirm
        );
        assert_eq!(s.classify("apri il garage"), Gate::Confirm);
        assert_eq!(s.classify("disattiva l'allarme"), Gate::Never);
        assert_eq!(s.classify("unlock the front door"), Gate::Never);
        assert_eq!(s.classify("apri la serratura"), Gate::Never);
    }

    #[test]
    fn entity_gates_from_standard_labels() {
        let c = SafetyCfg::default();
        assert_eq!(c.entity_gate("lock.front", "", "Front door"), Gate::Never);
        assert_eq!(
            c.entity_gate("alarm_control_panel.home", "", "Allarme"),
            Gate::Never
        );
        assert_eq!(
            c.entity_gate("cover.garage", "garage", "Basculante"),
            Gate::Never
        );
        assert_eq!(
            c.entity_gate("cover.ingresso", "gate", "Ingresso"),
            Gate::Never
        );
        assert_eq!(c.entity_gate("cover.x", "", "Cancello"), Gate::Never);
        assert_eq!(
            c.entity_gate("cover.soggiorno", "shutter", "Tapparella"),
            Gate::Confirm
        );
        assert_eq!(c.entity_gate("cover.x", "", "Tenda"), Gate::Confirm);
        assert_eq!(
            c.entity_gate("valve.acqua", "water", "Acqua"),
            Gate::Confirm
        );
        assert_eq!(c.entity_gate("switch.relay_3", "", "Garage"), Gate::Never);
        assert_eq!(
            c.entity_gate("switch.shelly", "", "Apri portone"),
            Gate::Never
        );
        assert_eq!(
            c.entity_gate("switch.tapparelle", "", "Tapparelle"),
            Gate::Confirm
        );
        assert_eq!(
            c.entity_gate("switch.p1", "", "Pulsante Serranda Switch 1"),
            Gate::Never
        );
        assert_eq!(
            c.entity_gate("switch.portatile", "", "Portatile"),
            Gate::Allow
        );
        assert_eq!(
            c.entity_gate("light.garage", "", "Luce garage"),
            Gate::Allow
        );
        assert_eq!(c.entity_gate("light.cucina", "", "Cucina"), Gate::Allow);
        assert_eq!(c.entity_gate("climate.casa", "", "Termostato"), Gate::Allow);
    }

    /// An integration may give one class to every cover it drives, a gate's motor included: the
    /// name says what the class does not, and the class never opens what the name keeps shut.
    #[test]
    fn a_covers_name_counts_whatever_its_class() {
        let c = SafetyCfg::default();
        for (class, name) in [
            ("shutter", "Cancello"),
            ("shutter", "Garage"),
            ("shutter", "Basculante"),
            ("shutter", "Serranda garage"),
            ("shutter", "Garage shutter"),
            ("shutter", "Rolltor"),
            ("shutter", "Front door"),
            ("shutter", "Porta blindata"),
            ("blind", "Driveway gate"),
            ("curtain", "Portone"),
            ("shade", "Haustür"),
            ("awning", "Tuinpoort"),
            ("window", "Porta"),
            ("damper", "Gate"),
            // The name says shutter, the class does not: as without a class.
            ("window", "Serranda"),
            ("", "Serranda"),
        ] {
            assert_eq!(
                c.entity_gate("cover.x", class, name),
                Gate::Never,
                "{class}: {name}"
            );
        }
        // The id says it too, when the name does not.
        assert_eq!(
            c.entity_gate("cover.cancello", "shutter", "Shelly 2PM"),
            Gate::Never
        );
        // A gateway is a box of the house's network, not a gate.
        for (id, name) in [
            ("cover.gateway_living_room", "Living room shutter"),
            ("cover.x", "Gateway shutter"),
            ("cover.x", "Shutter (Gateways 2)"),
        ] {
            assert_eq!(c.entity_gate(id, "shutter", name), Gate::Confirm, "{name}");
            assert_eq!(c.entity_gate(id, "", name), Gate::Confirm, "{name}");
        }
        assert_eq!(
            c.entity_gate("cover.gateway_gate", "shutter", "Shutter"),
            Gate::Never
        );
        assert_eq!(c.entity_gate("cover.x", "", "Gates"), Gate::Never);
        // A shutter or a blind in front of a door is no door.
        for (class, name) in [
            ("shutter", "Tapparella porta finestra"),
            ("shutter", "Porta finestra salone"),
            ("shutter", "Serranda cucina"),
            ("shutter", "Rollladen Terrassentür"),
            ("shutter", "Rolluik achterdeur"),
            ("blind", "Patio door blind"),
            ("curtain", "Tenda porta balcone"),
            ("shutter", "Tapparella"),
            ("shutter", "Kitchen"),
        ] {
            assert_eq!(
                c.entity_gate("cover.x", class, name),
                Gate::Confirm,
                "{class}: {name}"
            );
        }
    }

    #[test]
    fn german_and_dutch_doors_and_gates() {
        let c = SafetyCfg::default();
        for name in [
            "Tor",
            "Garagentor",
            "Garage links",
            "Hoftor",
            "Einfahrtstor",
            "Rolltor",
            "Tür",
            "Haustür",
            "Haustuer",
            "Türöffner",
            "Pforte",
            "Gartenpforte",
            "Schranke",
            "Toröffner",
            "Poort",
            "Tuinpoort",
            "Garagedeur",
            "Deur",
            "Voordeur",
            "Hek",
            "Tuinhek",
            "Slagboom",
        ] {
            assert_eq!(
                c.entity_gate("switch.relay", "", name),
                Gate::Never,
                "{name}"
            );
            assert_eq!(c.entity_gate("cover.x", "", name), Gate::Never, "{name}");
            assert_eq!(c.entity_gate("scene.x", "", name), Gate::Never, "{name}");
        }
        for name in ["Rollladen", "Jalousie", "Markise", "Rolluik", "Zonnescherm"] {
            assert_eq!(
                c.entity_gate("switch.relay", "", name),
                Gate::Confirm,
                "{name}"
            );
        }
        // Words that only look like them.
        for name in [
            "Motor",
            "Ventilator",
            "Monitor",
            "Torte",
            "Kleiderschrank",
            "Deurbel",
            "Heks",
            "Poortwachter lamp",
            "Tortuga",
        ] {
            let g = c.entity_gate("switch.relay", "", name);
            assert_ne!(g, Gate::Never, "{name}");
        }
        assert_eq!(c.entity_gate("switch.motor", "", "Motor"), Gate::Allow);
        // The door or the gate at the end of a compound, and the beginnings of their drives.
        for name in [
            "Tiefgaragentor",
            "Carporttor",
            "Eingangstor",
            "Zufahrtstor",
            "Seitentor",
            "Gartentür",
            "Kellertür",
            "Terrassentür",
            "Schiebetür",
            "Nebentuer",
            "Torantrieb",
            "Torsteuerung",
            "Türsummer",
            "Schuifpoort",
            "Oprijpoort",
            "Buitendeur",
            "Schuurdeur",
            "Tuindeur",
            "Kontor",
        ] {
            assert_eq!(
                c.entity_gate("switch.relay", "", name),
                Gate::Never,
                "{name}"
            );
        }
        for name in [
            "Motor",
            "Ventilator",
            "Monitor",
            "Rotor",
            "Traktor",
            "Projektor",
            "Detector",
            "Transistor",
            "Pastor",
            "Bibliothek",
            "Ambassadeur",
            "Deurbel",
            "Heks",
            "Torte",
        ] {
            assert_ne!(
                c.entity_gate("switch.relay", "", name),
                Gate::Never,
                "{name}"
            );
        }
        // German and Dutch locks.
        for name in [
            "Schloss",
            "Türschloss",
            "Riegel",
            "Verriegelung",
            "Entriegeln",
            "Slot",
            "Deurslot",
            "Nachtslot",
            "Voordeurslot",
        ] {
            assert_eq!(
                c.entity_gate("switch.relay", "", name),
                Gate::Never,
                "{name}"
            );
        }
        for name in ["Schokoriegel", "Schlosser", "Slotting", "Anschluss"] {
            assert_ne!(
                c.entity_gate("switch.relay", "", name),
                Gate::Never,
                "{name}"
            );
        }
        assert_eq!(c.entity_gate("light.tor", "", "Licht Tor"), Gate::Allow);
    }

    #[test]
    fn scenes_and_automations_are_read_by_name() {
        let c = SafetyCfg::default();
        assert_eq!(c.entity_gate("scene.open_gate", "", ""), Gate::Never);
        assert_eq!(
            c.entity_gate("automation.x", "", "Apri cancello"),
            Gate::Never
        );
        assert_eq!(
            c.entity_gate("scene.x", "", "Tapparelle giù"),
            Gate::Confirm
        );
        assert_eq!(c.entity_gate("scene.movie", "", "Movie"), Gate::Allow);
        assert_eq!(
            c.entity_gate("automation.lights", "", "Lights at dusk"),
            Gate::Allow
        );
    }

    #[test]
    fn scenes_scripts_and_buttons_act_anywhere() {
        for id in [
            "scene.movie",
            "script.good_night",
            "button.restart",
            "input_button.dinner",
            "automation.lights",
        ] {
            assert!(acts_anywhere(id), "{id}");
        }
        for id in [
            "light.scene",
            "switch.button",
            "input_boolean.guests",
            "cover.kitchen",
            "",
        ] {
            assert!(!acts_anywhere(id), "{id}");
        }
    }

    #[test]
    fn confirm_domains_by_default() {
        let c = SafetyCfg::default();
        assert!(c.confirm_domain("cover") && c.confirm_domain("valve"));
        assert!(!c.confirm_domain("light"));
    }

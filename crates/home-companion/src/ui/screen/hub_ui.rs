// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What Home Assistant's connection brings: the widget's pages, the cards, the lists.

use super::*;

impl<S: Screen> Ui<S> {
    /// Home Assistant's thread (cards, shopping lists): where the screen's ticks and choices
    /// go, and the lists chosen at first (empty = all).
    pub fn set_hub(&self, tx: Sender<HubCmd>, lists: Vec<String>) {
        *self.hub_tx.borrow_mut() = Some(tx);
        self.send_widget_want();
        self.choice.borrow_mut().lists = lists;
        self.choice.borrow_mut().calendars = self
            .settings
            .as_ref()
            .map(|s| s.calendars())
            .unwrap_or_default();
    }

    /// What the widget asks of Home Assistant now: only what the pages that are on show.
    pub(super) fn widget_want(&self) -> crate::ha::widgets::Want {
        let on = self.widget_on.borrow();
        let w = self.widget_ha.borrow();
        let has = |k: WidgetKind| on.iter().any(|p| p.kind == k);
        let mut want = crate::ha::widgets::Want {
            sensors: if has(WidgetKind::Sensors) {
                w.sensors.clone()
            } else {
                Vec::new()
            },
            player: if has(WidgetKind::Playing) {
                w.player.clone()
            } else {
                String::new()
            },
            people: if has(WidgetKind::Home) {
                w.people.clone()
            } else {
                None
            },
            openings: has(WidgetKind::Check) && w.openings,
            batteries: has(WidgetKind::Check) && w.batteries,
            ..Default::default()
        };
        // The board's tiles: their entities, the wide sensors' days, the Advanced services.
        self.board_want(&mut want);
        want
    }

    pub(super) fn send_widget_want(&self) {
        if let Some(tx) = self.hub_tx.borrow().as_ref() {
            let _ = tx.send(HubCmd::SetWidgets(self.widget_want()));
        }
    }

    /// Home Assistant's data in the widget's terms: each sensor with its day when it came (the
    /// change against 24 hours ago, never coloured).
    pub(super) fn apply_ha_widgets(&self) {
        let d = self.ha_widgets.borrow().clone();
        let now = now_unix() as i64;
        let curves = self.ha_curves.borrow();
        let mut data = self.widget_data.borrow_mut();
        data.sensors = d
            .sensors
            .iter()
            .map(|s| {
                let c = curves.get(&s.id);
                widgets::Trend {
                    key: s.id.clone(),
                    name: s.name.clone(),
                    value: s.value,
                    decimals: s.decimals,
                    unit: s.unit.clone(),
                    prev: c.map(|c| c.first),
                    pct: false,
                    points: c.map(|c| c.points.clone()).unwrap_or_default(),
                    low: c.map_or(s.value, |c| c.low.min(s.value)),
                    high: c.map_or(s.value, |c| c.high.max(s.value)),
                    at: now,
                    fresh: i64::MAX / 4,
                    max_age: i64::MAX / 4,
                }
            })
            .collect();
        data.check = d.check.clone();
        // Alfred's own AirPlay has its card already.
        data.playing = d
            .playing
            .clone()
            .filter(|_| self.desk.borrow().music.is_none());
        data.people = d.people.clone();
        drop(data);
        drop(curves);
        if self.screen.get_page() == "to-check" {
            self.refresh_to_check();
        }
        self.refresh_widget();
    }

    /// What Home Assistant's thread says.
    pub fn apply_hub(&self, m: HubMsg) {
        match m {
            HubMsg::Catalog(c) => *self.ha_catalog.borrow_mut() = c,
            HubMsg::Curve(entity, c) => {
                match c {
                    Some(c) => self.ha_curves.borrow_mut().insert(entity, c),
                    None => self.ha_curves.borrow_mut().remove(&entity),
                };
                self.apply_ha_widgets();
            }
            HubMsg::Widgets(d) => {
                *self.ha_widgets.borrow_mut() = d;
                self.apply_ha_widgets();
            }
            HubMsg::Card(ev) => {
                // A card that is `quiet` (an update with fresh values) neither sounds nor wakes.
                let chimes = ev.chimes();
                if matches!(&ev, crate::ha::events::CardEvent::Show(c) if c.camera.is_some()) {
                    self.house_camera.borrow_mut().came = Some(Instant::now());
                }
                let changed = self.desk.borrow_mut().ha_cards.apply(ev, Instant::now());
                if changed {
                    // Like a reminder: a soft wake and its sound, by day only.
                    if chimes && !self.desk.borrow().night_now {
                        self.wake(WakeSource::Conversation);
                        self.send(UiEvent::Reminder);
                    }
                    self.refresh_home();
                }
            }
            HubMsg::Link { up, last_seen } => {
                super::super::webview::set_ha_link(up, last_seen);
                self.board_link(up);
                self.hub_link(up);
                if up {
                    self.fire_next_alarm();
                    self.rooms_changed();
                }
            }
            HubMsg::RoomsChanged => self.rooms_changed(),
            HubMsg::Intercom(s) => {
                self.send(UiEvent::Intercom(crate::intercom::Cmd::Signal(s)));
            }
            HubMsg::Screen(true) => self.wake(WakeSource::HomeAssistant),
            HubMsg::Screen(false) => self.screen_off_by("Home Assistant"),
            HubMsg::Entities(e) => {
                self.choice.borrow_mut().known = e;
                self.render_choices();
            }
            HubMsg::Lists(active) => {
                {
                    let mut d = self.desk.borrow_mut();
                    d.shopping = (!active.is_empty())
                        .then(|| lists::with_active(d.shopping.as_deref().unwrap_or(&[]), &active));
                }
                self.render_shopping();
                self.refresh_home();
            }
            HubMsg::Items { list, items } => {
                if let Some(l) = self
                    .desk
                    .borrow_mut()
                    .shopping
                    .as_mut()
                    .and_then(|v| v.iter_mut().find(|l| l.entity == list))
                {
                    l.items = items;
                }
                self.render_shopping();
                self.refresh_home();
            }
            HubMsg::Tiles(s) => self.board_states(s),
            HubMsg::Called { id, ok, error } => self.board_called(id, ok, error),
        }
    }

    /// What the core tells Home Assistant of the alarms. The next one is kept, and told now only if
    /// Home Assistant is there: at the next connection it is, whatever it was meanwhile.
    pub(super) fn fire_alarm(&self, event_type: &str, data: serde_json::Value, fresh: bool) {
        use crate::ha::events::{ALARM_FRESH, NEXT_ALARM_EVENT};
        if event_type == NEXT_ALARM_EVENT {
            *self.next_alarm.borrow_mut() = Some(data);
            if self.hub_up.get().is_some() {
                self.fire_next_alarm();
            }
            return;
        }
        let event_type = event_type.to_string();
        self.hub_send(match fresh {
            true => HubCmd::FireFresh {
                event_type,
                data,
                until: Instant::now() + ALARM_FRESH,
            },
            false => HubCmd::Fire { event_type, data },
        });
    }

    fn fire_next_alarm(&self) {
        if let Some(data) = self.next_alarm.borrow().clone() {
            self.hub_send(HubCmd::Fire {
                event_type: crate::ha::events::NEXT_ALARM_EVENT.into(),
                data,
            });
        }
    }

    /// To Home Assistant's thread; nothing waits for it.
    fn hub_send(&self, cmd: HubCmd) {
        if let Some(tx) = self.hub_tx.borrow().as_ref() {
            let _ = tx.send(cmd);
        }
    }

    /// Which of Home Assistant's cards card `i` of the home is, if it is one.
    fn ha_card_nth(&self, i: usize) -> Option<usize> {
        let kinds = self.card_kinds.borrow();
        let ha = |k: &&'static str| cards::HA_KINDS.contains(k);
        kinds.get(i).filter(|k| ha(k))?;
        Some(kinds[..i].iter().filter(|k| ha(k)).count())
    }

    pub(super) fn ha_card_at(&self, i: usize) -> Option<crate::ha::events::HaCard> {
        let nth = self.ha_card_nth(i)?;
        self.desk.borrow().ha_cards.nth(nth).cloned()
    }

    /// The OK on card `i` of the home, when it is one of Home Assistant's.
    pub(super) fn ha_card_ok(&self, i: usize) -> bool {
        self.ha_card_nth(i).is_some_and(|n| self.ha_card_done(n))
    }

    /// The OK of the `nth` of Home Assistant's cards.
    pub(super) fn ha_card_done(&self, nth: usize) -> bool {
        let taken = self.desk.borrow_mut().ha_cards.take_nth(nth);
        let gone = taken.is_some();
        if gone {
            self.refresh_home();
        }
        // Told to Home Assistant (an automation may tick a task off, say): only a real OK, and
        // only for a card that has an id; a channel send, nothing waits for it. The body's own
        // (a missed alarm) is none of its business.
        if let Some(id) = taken
            .and_then(|card| card.id)
            .filter(|id| !id.starts_with(MISSED_ALARM))
            && let Some(tx) = self.hub_tx.borrow().as_ref()
        {
            let _ = tx.send(HubCmd::Fire {
                event_type: crate::ha::events::CARD_OK_EVENT.into(),
                data: crate::ha::events::card_ok_data(&id),
            });
        }
        gone
    }
}

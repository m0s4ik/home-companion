// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What Home Assistant's connection brings: the widget's pages, the cards, the lists.

use super::*;
use crate::ha::events::{self, CardEvent, CardSound, NotFired};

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
                // A card that is `quiet` (an update with fresh values) neither sounds nor wakes, and
                // an urgent one calls once, not again with each update.
                let mut calls = ev.chimes();
                let (mut urgent, mut sound) = (false, CardSound::Default);
                if let CardEvent::Show(c) = &ev {
                    (urgent, sound) = (c.urgent, c.sound);
                    if calls && urgent {
                        let cards = &mut self.desk.borrow_mut().ha_cards;
                        calls = cards.urgent_calls(c.id.as_deref(), Instant::now());
                    }
                }
                if matches!(&ev, CardEvent::Show(c) if c.camera.is_some()) {
                    self.house_camera.borrow_mut().came = Some(Instant::now());
                }
                let changed = self.desk.borrow_mut().ha_cards.apply(ev, Instant::now());
                if changed {
                    // Like a reminder: a soft wake and its sound, by day only; an urgent one always.
                    if calls && (urgent || !self.desk.borrow().night_now) {
                        self.wake(WakeSource::Conversation);
                        if sound != CardSound::None {
                            self.send(UiEvent::CardSound {
                                doorbell: sound == CardSound::Doorbell,
                                urgent,
                            });
                        }
                    }
                    self.refresh_home();
                }
            }
            HubMsg::Link { up, last_seen } => {
                super::super::webview::set_ha_link(up, last_seen);
                self.board_link(up);
                self.desk.borrow_mut().ha_cards.link(up);
                self.hub_link(up);
                self.ha_cards_changed();
                self.agenda_link(up);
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
                self.refresh_agenda();
                self.refresh_agenda_tile();
            }
            HubMsg::Lists(active) => {
                {
                    let mut d = self.desk.borrow_mut();
                    d.shopping = (!active.is_empty())
                        .then(|| lists::with_active(d.shopping.as_deref().unwrap_or(&[]), &active));
                }
                self.render_shopping();
                self.render_recipe();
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
            HubMsg::Fired { id, done } => self.ha_card_answered(id, done),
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

    pub(super) fn ha_card_at(&self, i: usize) -> Option<crate::ha::events::HaCard> {
        let nth = self.ha_card_nth(i)?;
        self.desk.borrow().ha_cards.nth(nth).cloned()
    }

    /// The OK on card `i` of the home, when it is one of Home Assistant's.
    pub(super) fn ha_card_ok(&self, i: usize) -> bool {
        self.ha_card_nth(i).is_some_and(|n| self.ha_card_done(n))
    }

    /// The buttons of the cards are there: not where the device is held to its room. What they do is
    /// an automation's, and a child's device has none of it.
    pub(super) fn card_buttons_shown(&self) -> bool {
        let demo = self.opts.demo.as_ref();
        !self.room_locked() && demo.is_none_or(|d| d.v02 != "home-card-buttons-locked")
    }

    /// Button `n` on card `i` of the home: Home Assistant is told, and once it has said so the card
    /// goes. Away, or if it does not take it, the card stays and says so: nothing is kept to be done
    /// later.
    pub(super) fn ha_card_action(&self, i: usize, n: usize) {
        if !self.card_buttons_shown() || self.card_moved(i) {
            return;
        }
        let Some((nth, card)) = self.ha_card_nth(i).zip(self.ha_card_at(i)) else {
            return;
        };
        let (Some(id), Some(button)) = (card.id, card.buttons.get(n)) else {
            return;
        };
        let now = Instant::now();
        let Some(ask) = self.desk.borrow_mut().ha_cards.ask(nth, n, now) else {
            return;
        };
        let sent = self.hub_up.get().is_some();
        log::info!(event = "card_action", sent = sent; "a card's button touched{}", if sent { "" } else { ": Home Assistant is away" });
        if sent {
            self.hub_send(HubCmd::Ask {
                id: ask,
                event_type: events::CARD_ACTION_EVENT.into(),
                data: events::card_action_data(&id, &button.id),
                until: now + events::CARD_ACTION_FRESH,
            });
            self.refresh_home();
        } else {
            self.ha_card_answered(ask, Err(NotFired::Away));
        }
    }

    /// What became of a button's touch.
    fn ha_card_answered(&self, ask: u64, done: Result<(), NotFired>) {
        let changed = self.desk.borrow_mut().ha_cards.answered(ask, done);
        if changed {
            self.ha_cards_changed();
        }
    }

    /// Cards with their buttons gone, or back: the home, and the camera's page, whose OK is theirs.
    pub(super) fn ha_cards_changed(&self) {
        self.refresh_home();
        self.house_camera_retitle();
    }

    /// The OK of the `nth` of Home Assistant's cards.
    pub(super) fn ha_card_done(&self, nth: usize) -> bool {
        let (failed, taken) = {
            let cards = &mut self.desk.borrow_mut().ha_cards;
            let failed = cards.failed().get(nth).copied().flatten().is_some();
            (failed, cards.take_nth(nth))
        };
        let gone = taken.is_some();
        if gone {
            self.refresh_home();
        }
        // Told to Home Assistant (an automation may tick a task off, say): only a real OK, and
        // only for a card that has an id; a channel send, nothing waits for it. The body's own
        // (a missed alarm, an appointment's notice) is none of its business, and the OK of a card whose button did nothing
        // only takes it away here.
        if let Some(id) = taken
            .filter(|_| !failed)
            .and_then(|card| card.id)
            .filter(|id| !agenda_ui::own_card(id))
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

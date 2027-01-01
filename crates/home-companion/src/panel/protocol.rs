// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the browser panel's process may ask the body, over `panel.sock`: one JSON object per
//! line, one answer per line. A closed list: an `op` not here does not exist for the panel.
//!
//! Without a device let in (`token`) only these pass: `hello` (the character's name, whether the
//! panel is on, whether `token` is good), `strings` (the panel's words), `pair.request`,
//! `pair.status`, `pair.qr`. With one: `session.end`, `schema`, `state`, `set`,
//! `shopping.list|add|done|remove`, `sessions.list|revoke`, and the widget's (widget_ops.rs:
//! `widgets.get|order|samples`, `search.start|status`, `quotes|cities|sensors.add|remove|move`,
//! `player.set`, `people.set`, `notes.list|add|edit|remove`, `undo`; their answers carry the pages'
//! previews as the screen draws them, `pages`), the radio's (radio_ops.rs:
//! `radio.add|remove|move|play|stop|status`), the background sounds' (sounds_ops.rs:
//! `sounds.status|order|level`), and the remote screen's (remote.rs:
//! `screen.status|start|frame|input|home|stop`). With the panel switched off every
//! op but `hello` and `strings` answers `off`.
//!
//! Every answer is built here from what the body chooses to say: settings through
//! [`crate::settings_model`] (only the `panel` items), the shopping lists' items, the devices'
//! names. Never the Home Assistant token or address, keys, photos, recordings, memories,
//! conversations or logs (a test puts such things in the state and reads every answer).
//!
//! Requests carry `peer` (the browser's address) and `agent` (`{browser, os}`), as the panel's
//! process saw them: shown on the screen, never trusted for anything else.

use serde_json::{Value, json};

use super::remote::{Confirm, Controller, End, Refusal as RemoteRefusal, Start, parse_events};
use super::sessions::{Agent, Now, Refusal, Rng, Sessions, Status};
use crate::settings_model::{self as model, SetError};
use crate::ui::lists::ShopList;

/// The longest item a shopping list gets from the panel.
pub const MAX_ITEM: usize = 200;

/// What the protocol needs from the body (the screen's thread; a fake in the tests).
pub trait PanelHost: model::Host {
    /// Settings → Access from the browser is on.
    fn panel_on(&self) -> bool;
    /// The screen may show the access dialog now (not at night, with do not disturb, during a
    /// conversation, a ring, another dialog…).
    fn can_ask(&self) -> bool;
    /// The character's name.
    fn name(&self) -> String;
    /// The words of `lang` (falling back to English key by key).
    fn words(&self, lang: &str) -> Box<dyn Fn(&str) -> String + '_>;
    /// The language codes there are words for.
    fn languages(&self) -> Vec<String>;
    /// Shows the dialog for a request just made.
    fn ask(&self, request: &super::sessions::Request);
    /// The shopping lists shown on the screen, with their open items.
    fn shopping(&self) -> Vec<ShopList>;
    /// Adds an item to a list (Home Assistant's `todo.add_item`).
    fn shopping_add(&self, list: &str, text: &str);
    /// Ticks an item off (`todo.update_item` completed: Home Assistant keeps it).
    fn shopping_done(&self, list: &str, uid: &str);
    /// Removes an item (`todo.remove_item`).
    fn shopping_remove(&self, list: &str, uid: &str);
    /// The device list changed (the screen's page redraws it).
    fn sessions_changed(&self);
    /// The widget's pages in the turn's order, each on or off.
    fn widget_pages(&self) -> Vec<(crate::ui::widgets::Page, bool)>;
    /// The page of the widget on the screen now (None: none, or not known).
    fn widget_showing(&self) -> Option<crate::ui::widgets::Page> {
        None
    }
    /// The markets, the other cities and the sensors chosen, page by page.
    fn widget_quotes(&self) -> crate::ui::widgets::Lists<crate::feeds::QuoteChoice>;
    fn widget_cities(&self) -> crate::ui::widgets::Lists<crate::feeds::CityChoice>;
    fn widget_sensors(&self) -> crate::ui::widgets::Lists<String>;
    /// The names given to pages.
    fn widget_names(&self) -> Vec<(crate::ui::widgets::Page, String)>;
    /// Starts a search on the feeds' thread (false: another one is still going).
    fn search_start(&self, id: &str, what: crate::feeds::What, q: &str, lang: &str) -> bool;
    fn search_state(&self, id: &str) -> crate::feeds::SearchState;
    /// What hit `key` of search `id` becomes (None: not one of its hits).
    fn search_choice(&self, id: &str, key: &str) -> Option<crate::feeds::Choice>;
    /// What the widget asks of Home Assistant (the user's choices, whether its pages are on or
    /// not), the catalogue of entities it may show, and a fresh catalogue asked for.
    fn widget_ha(&self) -> crate::ha::widgets::Want;
    fn ha_catalog(&self) -> Vec<crate::ha::widgets::Entity>;
    fn ha_catalog_refresh(&self);
    /// The board's notes (id, text); None: no brain to keep them.
    fn notes(&self) -> Option<Vec<(i64, String)>>;
    /// Asks the brain to write, change, remove a note (already checked).
    fn note_add(&self, text: &str);
    fn note_edit(&self, id: i64, text: &str);
    fn note_remove(&self, id: i64);
    /// Every page of the widget as the screen would draw it now, in `lang`'s words, in the
    /// turn's order (`widgets::panel_pages`): the page (None: nothing to show) and whether it
    /// is an example.
    fn widget_views(
        &self,
        lang: &str,
    ) -> Vec<(
        crate::ui::widgets::Page,
        Option<crate::ui::widgets::WidgetView>,
        bool,
    )>;
    /// An example page of every kind for the gallery, in `lang`'s words.
    fn widget_samples(&self, lang: &str) -> Vec<crate::ui::widgets::WidgetView>;
    /// The rows a search's hits will become (hit key → row) once the second half of the search
    /// came back (None: not yet, or never: the hits show without it).
    fn search_rows(
        &self,
        id: &str,
        lang: &str,
    ) -> Option<Vec<(String, crate::ui::widgets::WidgetRow)>> {
        let _ = (id, lang);
        None
    }
    /// The board (ui/board.rs) as it is in use.
    fn board(&self) -> crate::ui::board::Board {
        crate::ui::board::Board::default()
    }
    /// Replaces the board: validated against Home Assistant's catalogue, saved, followed and
    /// drawn (`Ui::replace_board`); the reasons of what was left out.
    fn board_replace(&self, b: crate::ui::board::Board) -> Vec<String> {
        let _ = b;
        vec!["no board here".into()]
    }
    /// The board's entities as the hub last told them, and the wide sensors' days.
    fn board_states(&self) -> crate::ha::widgets::States {
        Default::default()
    }
    fn board_curves(&self) -> std::collections::HashMap<String, crate::ha::widgets::Curve> {
        Default::default()
    }
    /// The icons in use (built in, and those read from the bundle's file).
    fn board_icons(&self) -> crate::ui::board::icons::Icons {
        Default::default()
    }
    /// The bundle's icons file (`icons/mdi.json`), for the icons' search (None: the built-in
    /// ones only).
    fn board_icons_file(&self) -> Option<std::path::PathBuf> {
        None
    }
    /// The radio's station on (None: off) and the favourites, as the screen holds them.
    fn radio_status(&self) -> Option<crate::radio::Status> {
        None
    }
    fn radio_favourites(&self) -> Vec<crate::radio::Station> {
        Vec::new()
    }
    /// Where the news come from (None: to choose).
    fn news_source(&self) -> Option<crate::radio::news::Source> {
        None
    }
    /// A command for the radio, sent to the core as the screen's own (already checked); a
    /// change of the favourites shows on the screen at once (radio_ops::favourites_after).
    fn radio_do(&self, c: crate::radio::Command) {
        let _ = c;
    }
    /// Starts search `id` of the radio's stations by name (`q` checked); false while another
    /// one still waits.
    fn radio_search(&self, id: &str, q: &str) -> bool {
        let _ = (id, q);
        false
    }
    fn radio_search_state(&self, id: &str) -> super::radio_ops::Search {
        let _ = id;
        super::radio_ops::Search::Unknown
    }
    /// `[radio] enabled` of this body: off, every radio request is refused (`radio_off`).
    fn radio_enabled(&self) -> bool {
        true
    }
    /// What the radio refused a moment ago (`list_full`, `bad_address`, `not_saved`,
    /// `no_news`): the
    /// panel's answers come before the radio has done the change, its next status says so.
    fn radio_refused(&self) -> Option<&'static str> {
        None
    }
    /// `[sounds] enabled` of this body: off, every sounds request is refused (`sounds_off`).
    fn sounds_enabled(&self) -> bool {
        true
    }
    /// The background sounds as the screen holds them (every sound in the user's order).
    fn sounds_status(&self) -> crate::sounds::Status {
        Default::default()
    }
    /// A command for the sounds, sent to the core as the screen's own (already checked); an
    /// order or a level shows on the screen at once (sounds_ops::status_after).
    fn sounds_do(&self, c: crate::sounds::Command) {
        let _ = c;
    }
    /// Settings → Access from the browser → Remote screen is on (on the device only).
    fn remote_enabled(&self) -> bool {
        false
    }
    /// Why the screen must not be sent or touched now ("camera", "qr"…); None: it may.
    fn remote_hidden(&self) -> Option<&'static str> {
        None
    }
    /// The latest frame of the screen, the capture kept going (Ok(None): none yet); Err: this
    /// screen cannot be read (why).
    fn remote_frame(&self) -> Result<Option<crate::ui::capture::Frame>, &'static str> {
        Err("renderer")
    }
    /// The remote's touches, in the picture's 0-1 coordinates: all queued, or none (false: the
    /// screen's queue is full).
    fn remote_touches(&self, touches: &[super::remote::Touch]) -> bool {
        let _ = touches;
        true
    }
    /// The remote asks for the home (out of a page that is not sent, where it cannot see to
    /// touch its way back); Err: not now (remote::home_allowed).
    fn remote_home(&self) -> Result<(), super::remote::Refusal> {
        Ok(())
    }
    /// Settings → Access from the browser → Ask on the screen first is on (on the device only).
    fn remote_confirm(&self) -> bool {
        false
    }
    /// The screen can show the question «… wants to control the screen» now.
    fn remote_can_ask(&self) -> bool {
        true
    }
    /// The screen asks whoever is in front of it to allow `controller` (Deny or Allow come back
    /// through [`remote_answer`]).
    fn remote_ask(&self, controller: &super::remote::Controller) {
        let _ = controller;
    }
    /// The session began (Some) or ended (None): the sign on the screen, the capture.
    fn remote_changed(&self, controller: Option<&super::remote::Controller>) {
        let _ = controller;
    }
}

fn err(code: &str) -> Value {
    json!({"ok": false, "error": code})
}

fn ok(mut v: Value) -> Value {
    v["ok"] = json!(true);
    v
}

fn str_of<'a>(req: &'a Value, k: &str) -> &'a str {
    req.get(k).and_then(Value::as_str).unwrap_or("")
}

/// The first of `wanted` (the browser's languages, best first) there are words for; English
/// otherwise.
pub fn pick_language(wanted: &[String], have: &[String]) -> String {
    wanted
        .iter()
        .map(|w| {
            w.split(['-', '_'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        })
        .find(|w| have.iter().any(|h| h == w))
        .unwrap_or_else(|| locale::DEFAULT.to_string())
}

fn lang_of(host: &dyn PanelHost, req: &Value) -> String {
    let wanted: Vec<String> = req
        .get("lang")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .take(8)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    pick_language(&wanted, &host.languages())
}

/// The panel's words in `lang`: every `panel_*` key of `[text]`, plus the few shared ones.
fn strings(host: &dyn PanelHost, lang: &str, keys: &[&str]) -> Value {
    let word = host.words(lang);
    let mut out = serde_json::Map::new();
    for k in keys {
        out.insert(
            (*k).to_string(),
            json!(word(k).replace("{name}", &host.name())),
        );
    }
    Value::Object(out)
}

/// The keys of the panel's words.
pub const STRING_KEYS: &[&str] = &[
    "panel_ask",
    "panel_refused",
    "panel_expired",
    "panel_busy",
    "panel_blocked",
    "panel_wait",
    "panel_cannot_ask",
    "panel_full",
    "panel_bad_ticket",
    "panel_off",
    "panel_error",
    "panel_saved",
    "panel_shopping_empty",
    "panel_shopping_none",
    "panel_devices_this",
    "panel_logout",
    "panel_device_line",
    "panel_search_quote",
    "panel_search_city",
    "panel_searching",
    "panel_search_none",
    "panel_search_failed",
    "panel_search_busy",
    "panel_search_wait",
    "panel_add",
    "panel_quotes_empty",
    "panel_cities_empty",
    "panel_list_full",
    "panel_exists",
    "panel_invalid",
    "panel_feeds_credit",
    "panel_notes",
    "panel_notes_placeholder",
    "panel_notes_empty",
    "panel_notes_hint",
    "panel_no_brain",
    "panel_edit",
    "panel_save",
    "panel_search_sensor",
    "panel_sensors_empty",
    "panel_search_player",
    "panel_people_hint",
    "panel_no_ha",
    "panel_tabs",
    "panel_tab_shopping",
    "panel_tab_settings",
    "panel_move",
    "panel_moved",
    "panel_order_saved",
    "panel_empty_next",
    "panel_empty_quotes",
    "panel_empty_weather",
    "panel_empty_cities",
    "panel_empty_shopping",
    "panel_empty_notes",
    "panel_empty_sensors",
    "panel_empty_check",
    "panel_empty_playing",
    "panel_empty_home",
    "panel_empty_custom",
    "panel_empty_radio",
    "panel_empty_sounds",
    "panel_empty_intercom",
    "panel_preview_sample",
    "panel_rows_prev",
    "panel_rows_next",
    "panel_shown_quotes",
    "panel_shown_cities",
    "panel_shown_sensors",
    "panel_already",
    "panel_choose",
    "panel_added",
    "panel_removed",
    "panel_undo",
    "panel_remove_x",
    "panel_check_what",
    "panel_which_player",
    "panel_player_chosen",
    "panel_who",
    "panel_what_next",
    "panel_what_quotes",
    "panel_src_quotes",
    "panel_what_weather",
    "panel_what_cities",
    "panel_src_cities",
    "panel_what_shopping",
    "panel_what_notes",
    "panel_what_sensors",
    "panel_src_sensors",
    "panel_what_check",
    "panel_what_playing",
    "panel_what_home",
    "panel_what_custom",
    "panel_what_radio",
    "panel_what_sounds",
    "panel_what_intercom",
    "panel_search_radio",
    "panel_add_radio",
    "panel_radio_mine",
    "panel_radio_listen_x",
    "panel_radio_stop_x",
    "panel_radio_add_x",
    "panel_radio_on_device",
    "panel_radio_now",
    "panel_radio_stop",
    "panel_radio_starting",
    "panel_radio_stopped",
    "panel_radio_by_hand",
    "panel_radio_address",
    "panel_radio_name",
    "panel_radio_listen",
    "panel_bad_address",
    "panel_radio_why_offline",
    "panel_radio_why_busy",
    "panel_radio_why_bad_query",
    "panel_radio_why_bad_answer",
    "panel_radio_src",
    "panel_radio_off",
    "panel_news",
    "panel_news_help",
    "panel_news_choose",
    "panel_news_address",
    "panel_news_use",
    "panel_news_starting",
    "panel_no_news",
    "panel_no_recent_news",
    "panel_no_news_source",
    "panel_not_saved",
    "sounds_all_off",
    "panel_sounds_mine",
    "panel_sounds_help",
    "panel_sounds_home",
    "panel_sounds_level_x",
    "panel_sounds_on",
    "panel_sounds_empty",
    "panel_sounds_off",
    "panel_sounds_credits",
    "panel_sounds_by",
    "panel_sounds_credits_help",
    "panel_bought",
    "panel_bought_label",
    "panel_add_to",
    "panel_shopping_hint",
    "panel_revoke_x",
    "panel_revoke_sure_x",
    "panel_revoke_sure",
    "panel_access_new_hint",
    "panel_last_used",
    "panel_no_widgets",
    "panel_finish",
    "panel_all_on",
    "panel_add_home",
    "panel_now_on",
    "panel_removed_home",
    "panel_add_another",
    "panel_page_name",
    "panel_page_name_help",
    "panel_remove_page",
    "panel_page_removed",
    "panel_help_weather",
    "panel_help_check",
    "panel_help_playing",
    "panel_check_openings",
    "panel_check_batteries",
    "panel_add_quote",
    "panel_add_city",
    "panel_add_sensor",
    "panel_choose_player",
    "panel_note_new",
    "panel_note_add",
    "panel_nothing_yet",
    "panel_ask_line",
    "panel_code_title",
    "panel_code_text",
    "panel_cancel",
    "panel_off_title",
    "panel_qr_old_title",
    "panel_pair_title",
    "panel_tab_screen",
    "panel_screen_title",
    "panel_screen_lead",
    "panel_screen_start",
    "panel_screen_stop",
    "panel_screen_off",
    "panel_screen_busy",
    "panel_screen_stopped",
    "panel_screen_ended",
    "panel_screen_hidden",
    "panel_screen_unavailable",
    "panel_screen_home",
    "panel_tab_home",
    "panel_home_sub",
    "panel_status_on",
    "panel_device_preview",
    "panel_preview_now",
    "panel_not_on_home",
    "panel_would_look",
    "panel_rotation",
    "panel_every",
    "panel_can_add",
    "panel_pos_of",
    "panel_pos_in",
    "panel_move_hint",
    "panel_showing_now",
    "panel_on_home",
    "panel_off_home_line",
    "panel_position",
    "panel_before",
    "panel_after",
    "panel_reorder",
    "panel_all",
    "panel_only_these",
    "panel_keep_one",
    "panel_lists_edit_in",
    "panel_rotation_in",
    "panel_night_hours",
    "panel_from",
    "panel_to",
    "panel_shopping_sub",
    "panel_to_buy",
    "panel_screen_ro",
    "panel_revoke",
    "panel_revoked",
    "panel_retry",
    "panel_screen_sub",
    "panel_screen_ready_title",
    "panel_screen_ready_text",
    "panel_screen_sign",
    "panel_screen_off_title",
    "panel_screen_private_title",
    "panel_screen_busy_title",
    "panel_screen_busy_by",
    "panel_screen_stopped_title",
    "panel_screen_lost_title",
    "panel_screen_lost",
    "panel_screen_state_ready",
    "panel_screen_state_live",
    "panel_screen_state_mine",
    "panel_screen_state_paused",
    "panel_screen_state_private",
    "panel_screen_state_off",
    "panel_screen_state_busy",
    "panel_screen_state_stopped",
    "panel_screen_state_lost",
    "panel_screen_state_waiting",
    "panel_screen_state_denied",
    "panel_screen_state_unanswered",
    "panel_screen_state_cannotask",
    "panel_screen_will_ask",
    "panel_screen_waiting_title",
    "panel_screen_waiting",
    "panel_screen_denied_title",
    "panel_screen_denied",
    "panel_screen_unanswered_title",
    "panel_screen_unanswered",
    "panel_screen_cannotask_title",
    "panel_screen_cannotask",
    "panel_screen_fps",
    "panel_screen_home_done",
    "panel_screen_home_here",
    "panel_screen_in_use",
    "panel_slow_down",
    "panel_screen_stopped_here",
    "panel_fact_tap",
    "panel_fact_tap_text",
    "panel_fact_seen",
    "panel_fact_seen_text",
    "panel_fact_private",
    "panel_fact_private_text",
    "panel_access",
    "panel_access_on",
    "panel_access_off",
    "panel_screen",
    "panel_tab_board",
    "panel_board_sub",
    "panel_board_pages",
    "panel_board_widgets",
    "panel_board_add_page",
    "panel_board_add_widget",
    "panel_board_empty",
    "panel_board_cell_add",
    "panel_board_move_here",
    "panel_board_tile_of",
    "panel_board_tile",
    "panel_board_pick",
    "panel_board_done",
    "panel_board_never",
    "panel_board_add_title",
    "panel_board_at",
    "panel_board_search",
    "panel_board_change",
    "panel_board_name",
    "panel_board_icon",
    "panel_board_icon_default",
    "panel_board_icon_reset",
    "panel_board_icons_search",
    "panel_board_icons_some",
    "panel_board_size",
    "panel_board_kind",
    "panel_board_kind_button",
    "panel_board_kind_sensor",
    "panel_board_kind_level",
    "panel_board_confirm",
    "panel_board_confirm_hint",
    "panel_board_confirm_off",
    "panel_board_advanced",
    "panel_board_advanced_hint",
    "panel_board_service",
    "panel_board_data",
    "panel_board_apply",
    "panel_board_bad_json",
    "panel_board_bad_service",
    "panel_board_move",
    "panel_board_move_hint",
    "panel_board_moved",
    "panel_board_delete",
    "panel_board_no_room",
    "panel_board_dropped",
    "panel_board_page_name",
    "panel_board_widget_name",
    "panel_board_page_hint",
    "panel_board_widget_hint",
    "panel_board_remove_page",
    "panel_board_remove_widget",
    "panel_board_edit_in",
    "ha_short",
    "talk",
    "more",
];

fn shopping_json(lists: &[ShopList]) -> Value {
    json!({"lists": lists.iter().map(|l| json!({
        "entity": l.entity,
        "name": l.name,
        "items": l.items.iter().map(|(uid, text)| json!({"uid": uid, "text": text})).collect::<Vec<_>>(),
    })).collect::<Vec<_>>()})
}

/// An item's text from the panel: one line, trimmed, at most [`MAX_ITEM`] characters, none of
/// them control characters.
pub fn clean_item(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > MAX_ITEM || t.chars().any(char::is_control) {
        return None;
    }
    Some(t.to_string())
}

/// One request → its answer.
pub fn handle(
    host: &dyn PanelHost,
    sessions: &mut Sessions,
    req: &Value,
    now: Now,
    rng: Rng,
) -> Value {
    let op = str_of(req, "op");
    let token = str_of(req, "token");
    let peer = str_of(req, "peer");
    let agent = req
        .get("agent")
        .map(|a| Agent::clean(str_of(a, "browser"), str_of(a, "os")))
        .unwrap_or_default();
    // Whatever needs no device let in is limited for everyone together: a flood from many
    // addresses never keeps the screen's thread busy.
    let open_op = matches!(
        op,
        "hello" | "strings" | "pair.request" | "pair.status" | "pair.qr"
    );
    if open_op && !sessions.open_call(now) {
        return err("busy");
    }
    match op {
        "hello" => {
            let session = host.panel_on() && sessions.check(token, now).is_some();
            return ok(json!({"name": host.name(), "on": host.panel_on(), "session": session}));
        }
        "strings" => {
            let lang = lang_of(host, req);
            return ok(json!({"lang": lang, "strings": strings(host, &lang, STRING_KEYS)}));
        }
        _ => {}
    }
    if !host.panel_on() {
        return err("off");
    }
    let refusal = |r: Refusal| err(r.key());
    match op {
        "pair.request" => {
            // While someone controls the screen from a browser no access dialog opens: the remote
            // could answer it.
            let can = host.can_ask() && !sessions.remote.active();
            return match sessions.request(peer, agent, can, now, rng) {
                Ok(r) => {
                    host.ask(&r);
                    log::info!(event = "panel", peer = peer; "browser access asked from {peer}");
                    ok(json!({"id": r.id, "code": r.code}))
                }
                Err(r) => refusal(r),
            };
        }
        "pair.status" => {
            return match sessions.status(str_of(req, "id"), now) {
                Status::Waiting => ok(json!({"status": "waiting"})),
                Status::Refused => ok(json!({"status": "refused"})),
                Status::Expired => ok(json!({"status": "expired"})),
                Status::Unknown => ok(json!({"status": "unknown"})),
                Status::Allowed(t) => {
                    host.sessions_changed();
                    ok(json!({"status": "allowed", "token": t}))
                }
            };
        }
        "pair.qr" => {
            return match sessions.redeem(str_of(req, "ticket"), peer, agent, now, rng) {
                Ok(t) => {
                    host.sessions_changed();
                    ok(json!({"token": t}))
                }
                Err(r) => refusal(r),
            };
        }
        _ => {}
    }
    let Some((me, my_agent)) = sessions
        .check(token, now)
        .map(|s| (s.hash.clone(), s.agent.clone()))
    else {
        return err("no_session");
    };
    if op.starts_with("screen.") {
        return screen_op(host, sessions, &me, &my_agent, peer, op, req, now);
    }
    if super::board_ops::OPS.contains(&op) {
        let alive: Vec<String> = sessions.list(now).iter().map(|s| s.hash.clone()).collect();
        sessions.searches.keep_only(&alive);
        sessions.board.keep_only(&alive);
        let lang = lang_of(host, req);
        let who = super::widget_ops::Caller {
            me: &me,
            lang: &lang,
            now,
        };
        return super::board_ops::handle(
            host,
            &mut sessions.board,
            &mut sessions.searches,
            &who,
            op,
            req,
        );
    }
    if super::radio_ops::OPS.contains(&op) {
        let alive: Vec<String> = sessions.list(now).iter().map(|s| s.hash.clone()).collect();
        sessions.searches.keep_only(&alive);
        let lang = lang_of(host, req);
        let who = super::widget_ops::Caller {
            me: &me,
            lang: &lang,
            now,
        };
        return super::radio_ops::handle(host, &mut sessions.searches, &who, op, req);
    }
    if super::sounds_ops::OPS.contains(&op) {
        let lang = lang_of(host, req);
        return super::sounds_ops::handle(host, op, req, &lang);
    }
    if super::widget_ops::OPS.contains(&op) {
        let alive: Vec<String> = sessions.list(now).iter().map(|s| s.hash.clone()).collect();
        sessions.searches.keep_only(&alive);
        let lang = lang_of(host, req);
        let who = super::widget_ops::Caller {
            me: &me,
            lang: &lang,
            now,
        };
        return super::widget_ops::handle(host, &mut sessions.searches, &who, op, req, rng);
    }
    match op {
        "session.end" => {
            sessions.end(token);
            remote_sweep(host, sessions, now);
            host.sessions_changed();
            ok(json!({}))
        }
        "schema" => {
            let lang = lang_of(host, req);
            let word = host.words(&lang);
            ok(model::panel_schema(host, &*word))
        }
        "state" => ok(json!({"values": model::panel_state(host)})),
        "set" => match model::panel_set(
            host,
            str_of(req, "key"),
            req.get("value").unwrap_or(&Value::Null),
        ) {
            Ok(()) => {
                let key = str_of(req, "key");
                let mut a = json!({"values": model::panel_state(host)});
                // What the previews show changed with it: the pages come along.
                if key.starts_with("widgets")
                    || key.starts_with("check_")
                    || matches!(key, "lists" | "calendars")
                {
                    a["pages"] = super::widget_ops::pages(host, &lang_of(host, req));
                }
                ok(a)
            }
            Err(SetError::Unknown) => err("unknown_key"),
            Err(SetError::Invalid) => err("invalid"),
        },
        "shopping.list" => ok(shopping_json(&host.shopping())),
        "shopping.add" => {
            let list = str_of(req, "list");
            let Some(text) = clean_item(str_of(req, "text")) else {
                return err("invalid");
            };
            if !host.shopping().iter().any(|l| l.entity == list) {
                return err("invalid");
            }
            host.shopping_add(list, &text);
            ok(json!({}))
        }
        "shopping.done" | "shopping.remove" => {
            let (list, uid) = (str_of(req, "list"), str_of(req, "uid"));
            let known = host
                .shopping()
                .iter()
                .any(|l| l.entity == list && l.items.iter().any(|(u, _)| u == uid));
            if !known {
                return err("invalid");
            }
            if op == "shopping.done" {
                host.shopping_done(list, uid);
            } else {
                host.shopping_remove(list, uid);
            }
            ok(shopping_json(&host.shopping()))
        }
        "sessions.list" => {
            let list: Vec<Value> = sessions
                .list(now)
                .iter()
                .map(|s| {
                    json!({"id": s.id(), "browser": s.agent.browser, "os": s.agent.os,
                           "peer": s.peer, "created": s.created, "last_used": s.last_used,
                           "current": s.hash == me})
                })
                .collect();
            ok(json!({"sessions": list}))
        }
        "sessions.revoke" => {
            let gone = sessions.revoke(str_of(req, "id"));
            remote_sweep(host, sessions, now);
            host.sessions_changed();
            if gone { ok(json!({})) } else { err("invalid") }
        }
        _ => err("unknown_op"),
    }
}

/// Ends the remote screen's session when its device went quiet or is no longer let in (the
/// screen calls it every second too).
pub fn remote_sweep(host: &dyn PanelHost, sessions: &mut Sessions, now: Now) {
    let alive: Vec<String> = sessions.list(now).iter().map(|s| s.hash.clone()).collect();
    let gone = match sessions.remote.keep_only(&alive) {
        Some(c) => Some((c, End::Revoked)),
        None => sessions.remote.expire(now.mono),
    };
    if let Some((c, why)) = gone {
        remote_ended(host, &c, why);
    }
}

/// Ends the remote screen's session (if any) for `why`: Stop on the screen, the switch off.
pub fn remote_stop(host: &dyn PanelHost, sessions: &mut Sessions, why: End, now: Now) {
    if let Some(c) = sessions.remote.stop(why, now.mono) {
        remote_ended(host, &c, why);
    }
}

/// Deny or Allow on the screen's question: the session it asked for ends, or is in control.
pub fn remote_answer(host: &dyn PanelHost, sessions: &mut Sessions, yes: bool, now: Now) {
    if sessions.remote.asking().is_none() {
        return;
    }
    if !yes {
        remote_stop(host, sessions, End::Denied, now);
        return;
    }
    if let Some(c) = sessions.remote.allow(now.mono) {
        log::info!(event = "remote_screen", action = "allowed", peer = c.peer.as_str();
                   "remote screen: {} on {} ({}) allowed on the screen, in control",
                   c.agent.browser, c.agent.os, c.peer);
        host.remote_changed(Some(&c));
    }
}

fn remote_ended(host: &dyn PanelHost, c: &Controller, why: End) {
    log::info!(event = "remote_screen", action = "stop", why = why.key(), peer = c.peer.as_str(),
               secs = c.since.elapsed().as_secs();
               "remote screen: {} on {} ({}) stopped: {}", c.agent.browser, c.agent.os, c.peer, why.key());
    host.remote_changed(None);
}

/// `screen.*`: the remote screen (remote.rs), for a device let in (`me`).
#[allow(clippy::too_many_arguments)]
fn screen_op(
    host: &dyn PanelHost,
    sessions: &mut Sessions,
    me: &str,
    agent: &Agent,
    peer: &str,
    op: &str,
    req: &Value,
    now: Now,
) -> Value {
    remote_sweep(host, sessions, now);
    let t = now.mono;
    let refused = |r: RemoteRefusal| {
        if matches!(
            r,
            RemoteRefusal::Off
                | RemoteRefusal::Busy
                | RemoteRefusal::Stopped
                | RemoteRefusal::Denied
                | RemoteRefusal::Unanswered
                | RemoteRefusal::CannotAsk
        ) {
            log::info!(event = "remote_screen", action = "denied", why = r.key(), peer = peer;
                       "remote screen: {} on {} ({peer}) refused: {}", agent.browser, agent.os, r.key());
        }
        err(r.key())
    };
    match op {
        "screen.status" => {
            let c = sessions.remote.controller.as_ref();
            // Who is in control, when it is another device: what the screen's sign says
            // («Controlled by Safari on iPhone»), never its address.
            let by = c
                .filter(|c| c.hash != me)
                .map(|c| json!({"browser": c.agent.browser, "os": c.agent.os}));
            ok(json!({
                "enabled": host.remote_enabled(),
                "confirm": host.remote_confirm(),
                "active": c.is_some(),
                "mine": c.is_some_and(|c| c.hash == me),
                "waiting": c.is_some_and(|c| c.hash == me && !c.allowed),
                "by": by,
            }))
        }
        "screen.start" => {
            let confirm = if !host.remote_confirm() {
                Confirm::No
            } else if host.remote_can_ask() {
                Confirm::Ask
            } else {
                Confirm::CannotAsk
            };
            match sessions
                .remote
                .start(me, agent, peer, host.remote_enabled(), confirm, t)
            {
                Ok(Start::Live) => {
                    log::info!(event = "remote_screen", action = "start", peer = peer;
                               "remote screen: {} on {} ({peer}) in control", agent.browser, agent.os);
                    host.remote_changed(sessions.remote.controller.as_ref());
                    ok(json!({}))
                }
                Ok(Start::Replaced) => {
                    host.remote_changed(sessions.remote.controller.as_ref());
                    ok(json!({}))
                }
                Ok(Start::Ask) => {
                    log::info!(event = "remote_screen", action = "ask", peer = peer;
                               "remote screen: {} on {} ({peer}) asks, the screen asks the room",
                               agent.browser, agent.os);
                    if let Some(c) = sessions.remote.asking() {
                        host.remote_ask(c);
                    }
                    ok(json!({"waiting": true}))
                }
                Ok(Start::Asking) => ok(json!({"waiting": true})),
                Err(r) => refused(r),
            }
        }
        "screen.stop" => {
            // Also while the screen still asks (Cancel in the browser): then as if nobody
            // answered, so a loop of start and stop cannot keep putting the question up.
            if sessions.remote.owns(me) {
                let why = if sessions.remote.asking().is_some() {
                    End::Unanswered
                } else {
                    End::Browser
                };
                remote_stop(host, sessions, why, now);
            }
            ok(json!({}))
        }
        "screen.frame" => {
            match sessions.remote.check(me, t) {
                Ok(()) => {}
                // Kept alive while the screen asks: nothing to see yet.
                Err(RemoteRefusal::Waiting) => return ok(json!({"waiting": true})),
                Err(r) => return refused(r),
            }
            if let Some(why) = host.remote_hidden() {
                return ok(json!({"hidden": why}));
            }
            let after = req.get("after").and_then(Value::as_u64).unwrap_or(0);
            match host.remote_frame() {
                Ok(Some(f)) if f.seq != after => ok(json!({
                    "seq": f.seq,
                    "width": f.width,
                    "height": f.height,
                    "jpeg": f.b64.as_str(),
                })),
                Ok(_) => ok(json!({"same": true})),
                Err(why) => json!({"ok": false, "error": "screen_unavailable", "why": why}),
            }
        }
        "screen.home" => {
            if let Err(r) = sessions.remote.check(me, t) {
                return refused(r);
            }
            match host.remote_home() {
                Ok(()) => ok(json!({})),
                Err(r) => refused(r),
            }
        }
        "screen.input" => {
            if let Err(r) = sessions.remote.check(me, t) {
                return refused(r);
            }
            if host.remote_hidden().is_some() {
                return err("screen_hidden");
            }
            let Some(events) = parse_events(req.get("events").unwrap_or(&Value::Null)) else {
                return err("invalid");
            };
            if !sessions.remote.allow_events(events.len(), t) {
                return refused(RemoteRefusal::SlowDown);
            }
            if !host.remote_touches(&events) {
                return refused(RemoteRefusal::SlowDown);
            }
            ok(json!({}))
        }
        _ => err("unknown_op"),
    }
}

#[cfg(test)]
mod tests;

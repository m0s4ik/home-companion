// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use crate::settings_model::tests::FakeHost;
use std::cell::{Cell, RefCell};

struct Host {
    model: FakeHost,
    on: Cell<bool>,
    can: Cell<bool>,
    asked: RefCell<Vec<String>>,
    lists: RefCell<Vec<ShopList>>,
    calls: RefCell<Vec<String>>,
    searches: RefCell<std::collections::HashMap<String, crate::feeds::SearchState>>,
    notes: RefCell<Option<Vec<(i64, String)>>>,
    remote_on: Cell<bool>,
    remote_confirm: Cell<bool>,
    remote_can_ask: Cell<bool>,
    remote_asks: RefCell<Vec<String>>,
    hidden: Cell<Option<&'static str>>,
    touches: RefCell<Vec<crate::panel::remote::Touch>>,
    signs: RefCell<Vec<Option<String>>>,
    board: RefCell<crate::ui::board::Board>,
    radio_favs: RefCell<Vec<crate::radio::Station>>,
    radio_on: RefCell<Option<crate::radio::Status>>,
    news: RefCell<Option<crate::radio::news::Source>>,
    radio_cmds: RefCell<Vec<crate::radio::Command>>,
    radio_searches: RefCell<crate::panel::radio_ops::Searches>,
    /// What the directory answers a search at once (None: no answer yet).
    radio_answer: RefCell<Option<Result<Vec<crate::radio::Station>, crate::radio::DirError>>>,
    radio_enabled: Cell<bool>,
    radio_refused: Cell<Option<&'static str>>,
    sounds: RefCell<crate::sounds::Status>,
    sounds_cmds: RefCell<Vec<crate::sounds::Command>>,
    sounds_enabled: Cell<bool>,
}

impl model::Host for Host {
    fn settings(&self) -> Option<&crate::settings::Settings> {
        self.model.settings()
    }
    fn live(&self, key: &str) -> Option<Value> {
        self.model.live(key)
    }
    fn dynamic_options(&self, key: &str) -> Vec<(String, String)> {
        self.model.dynamic_options(key)
    }
    fn apply(&self, change: model::Change) {
        self.model.apply(change)
    }
}

impl PanelHost for Host {
    fn panel_on(&self) -> bool {
        self.on.get()
    }
    fn can_ask(&self) -> bool {
        self.can.get()
    }
    fn name(&self) -> String {
        "Alfred".into()
    }
    fn words(&self, lang: &str) -> Box<dyn Fn(&str) -> String + '_> {
        let l = locale::load_or_english(&locale::repo_locales(), lang).unwrap();
        Box::new(move |k| l.text(k).to_string())
    }
    fn languages(&self) -> Vec<String> {
        vec!["en".into(), "it".into()]
    }
    fn ask(&self, r: &crate::panel::sessions::Request) {
        self.asked.borrow_mut().push(r.code.clone());
    }
    fn shopping(&self) -> Vec<ShopList> {
        self.lists.borrow().clone()
    }
    fn shopping_add(&self, list: &str, text: &str) {
        self.calls.borrow_mut().push(format!("add {list} {text}"));
    }
    fn shopping_done(&self, list: &str, uid: &str) {
        self.calls.borrow_mut().push(format!("done {list} {uid}"));
        crate::ui::lists::remove(&mut self.lists.borrow_mut(), list, uid);
    }
    fn shopping_remove(&self, list: &str, uid: &str) {
        self.calls.borrow_mut().push(format!("remove {list} {uid}"));
        crate::ui::lists::remove(&mut self.lists.borrow_mut(), list, uid);
    }
    fn sessions_changed(&self) {}
    fn board(&self) -> crate::ui::board::Board {
        self.board.borrow().clone()
    }
    fn board_replace(&self, b: crate::ui::board::Board) -> Vec<String> {
        let (b, why) = crate::ui::board::validate(b, &self.ha_catalog());
        *self.board.borrow_mut() = b;
        why
    }
    fn remote_enabled(&self) -> bool {
        self.remote_on.get()
    }
    fn remote_confirm(&self) -> bool {
        self.remote_confirm.get()
    }
    fn remote_can_ask(&self) -> bool {
        self.remote_can_ask.get()
    }
    fn remote_ask(&self, c: &crate::panel::remote::Controller) {
        self.remote_asks
            .borrow_mut()
            .push(format!("{} {}", c.agent.browser, c.agent.os));
    }
    fn remote_hidden(&self) -> Option<&'static str> {
        self.hidden.get()
    }
    fn remote_frame(&self) -> Result<Option<crate::ui::capture::Frame>, &'static str> {
        Ok(Some(crate::ui::capture::Frame {
            seq: 3,
            width: 2,
            height: 1,
            jpeg: std::sync::Arc::new(b"jpeg".to_vec()),
            b64: std::sync::Arc::new("anBlZw==".into()),
        }))
    }
    fn remote_touches(&self, t: &[crate::panel::remote::Touch]) -> bool {
        self.touches.borrow_mut().extend_from_slice(t);
        true
    }
    fn remote_changed(&self, c: Option<&crate::panel::remote::Controller>) {
        self.signs
            .borrow_mut()
            .push(c.map(|c| format!("{} {}", c.agent.browser, c.agent.os)));
    }
    fn widget_pages(&self) -> Vec<(crate::ui::widgets::Page, bool)> {
        let order = model::widget_order(self);
        let on = self.model.settings.widgets().0;
        order.iter().map(|k| (*k, on.contains(k))).collect()
    }
    fn widget_showing(&self) -> Option<crate::ui::widgets::Page> {
        Some(crate::ui::widgets::Kind::Quotes.into())
    }
    fn widget_quotes(&self) -> crate::ui::widgets::Lists<crate::feeds::QuoteChoice> {
        self.model.settings.quotes()
    }
    fn widget_cities(&self) -> crate::ui::widgets::Lists<crate::feeds::CityChoice> {
        self.model.settings.cities()
    }
    fn widget_sensors(&self) -> crate::ui::widgets::Lists<String> {
        self.model.settings.sensors()
    }
    fn widget_names(&self) -> Vec<(crate::ui::widgets::Page, String)> {
        self.model.settings.widget_names()
    }
    fn search_start(&self, id: &str, what: crate::feeds::What, q: &str, _lang: &str) -> bool {
        use crate::feeds::*;
        let mut s = self.searches.borrow_mut();
        if s.values().any(|x| *x == SearchState::Waiting) {
            return false;
        }
        // A canned answer: the words searched become a hit's name (they are a source's
        // text now).
        if what.from_catalogue() {
            let f = crate::ha::widgets::search(&self.ha_catalog(), what, q);
            s.insert(id.into(), SearchState::Done(f));
            return true;
        }
        let found = match what {
            What::Quote => vec![Found {
                hit: Hit {
                    key: "yahoo:AAPL".into(),
                    name: q.into(),
                    detail: "AAPL · NASDAQ".into(),
                },
                choice: Choice::Quote(QuoteChoice {
                    source: Source::Yahoo,
                    id: "AAPL".into(),
                    name: clean_name(q),
                }),
            }],
            _ => vec![Found {
                hit: Hit {
                    key: "city:7".into(),
                    name: q.into(),
                    detail: "Region, XX".into(),
                },
                choice: Choice::City(CityChoice {
                    id: 7,
                    name: clean_name(q),
                    region: "Region".into(),
                    country: "XX".into(),
                    lat: 1.5,
                    lon: 2.5,
                }),
            }],
        };
        s.insert(id.into(), SearchState::Done(found));
        true
    }
    fn search_state(&self, id: &str) -> crate::feeds::SearchState {
        self.searches
            .borrow()
            .get(id)
            .cloned()
            .unwrap_or(crate::feeds::SearchState::Unknown)
    }
    fn notes(&self) -> Option<Vec<(i64, String)>> {
        self.notes.borrow().clone()
    }
    fn widget_ha(&self) -> crate::ha::widgets::Want {
        model::widget_ha(self)
    }
    /// The catalogue of the fixture: it holds a lock, an alarm, a camera with a token.
    fn ha_catalog(&self) -> Vec<crate::ha::widgets::Entity> {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/ha/widgets-get-states.json"),
        )
        .unwrap();
        crate::ha::widgets::parse_catalog(&text).unwrap()
    }
    fn ha_catalog_refresh(&self) {}
    fn note_add(&self, text: &str) {
        self.calls.borrow_mut().push(format!("note add {text}"));
    }
    fn note_edit(&self, id: i64, text: &str) {
        self.calls
            .borrow_mut()
            .push(format!("note edit {id} {text}"));
    }
    fn note_remove(&self, id: i64) {
        self.calls.borrow_mut().push(format!("note remove {id}"));
    }
    /// The samples for the pages that wait or show at times; the notes are the host's own.
    fn widget_views(
        &self,
        lang: &str,
    ) -> Vec<(
        crate::ui::widgets::Page,
        Option<crate::ui::widgets::WidgetView>,
        bool,
    )> {
        use crate::ui::screen::samples;
        let l = locale::load_or_english(&locale::repo_locales(), lang).unwrap();
        let w = samples::words(&l);
        let s = samples::samples(&l);
        let notes: Vec<String> = self
            .notes
            .borrow()
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|n| n.1)
            .collect();
        let order: Vec<_> = self.widget_pages().into_iter().map(|x| x.0).collect();
        let picks = crate::ui::widgets::picks_of(
            &order,
            &crate::ui::widgets::AllLists {
                quotes: &self.widget_quotes(),
                cities: &self.widget_cities(),
                sensors: &self.widget_sensors(),
                names: &self.widget_names(),
            },
            &|id| id.to_string(),
            &|k| l.text(k).to_string(),
        );
        let radio = crate::ui::radio_view::source(
            self.radio_on.borrow().as_ref(),
            &self.radio_favs.borrow(),
            &|k| l.text(k).to_string(),
        );
        let sounds = self
            .sounds_enabled
            .get()
            .then(|| {
                let s = self.sounds.borrow();
                let order =
                    crate::ui::sounds_view::PadOrder::fresh(&s, crate::ui::sounds_view::PADS);
                crate::ui::sounds_view::source(&s, &order, &|k| l.text(k).to_string())
            })
            .flatten();
        let real = crate::ui::widgets::Sources {
            notes: &notes,
            picks: &picks,
            radio: Some(&radio),
            sounds: sounds.as_ref(),
            ..Default::default()
        };
        let chosen = crate::ui::widgets::Chosen {
            check: true,
            ..Default::default()
        };
        crate::ui::widgets::panel_pages(
            &real,
            &s.sources(),
            &chosen,
            &order,
            &w,
            samples::NOW,
            samples::NOW,
            &samples::local,
        )
    }
    fn widget_samples(&self, lang: &str) -> Vec<crate::ui::widgets::WidgetView> {
        use crate::ui::screen::samples;
        let l = locale::load_or_english(&locale::repo_locales(), lang).unwrap();
        let s = samples::samples(&l);
        crate::ui::widgets::Kind::ALL
            .into_iter()
            .filter_map(|k| {
                crate::ui::widgets::page(
                    &s.sources(),
                    k,
                    &samples::words(&l),
                    samples::NOW,
                    &samples::local,
                )
            })
            .collect()
    }
    fn search_rows(
        &self,
        _id: &str,
        _lang: &str,
    ) -> Option<Vec<(String, crate::ui::widgets::WidgetRow)>> {
        Some(vec![(
            "yahoo:AAPL".into(),
            crate::ui::widgets::WidgetRow {
                right: "189.20 $".into(),
                curve: vec![0.0, 1.0],
                ..Default::default()
            },
        )])
    }
    fn search_choice(&self, id: &str, key: &str) -> Option<crate::feeds::Choice> {
        match self.searches.borrow().get(id) {
            Some(crate::feeds::SearchState::Done(f)) => f
                .iter()
                .find(|x| x.hit.key == key)
                .map(|x| x.choice.clone()),
            _ => None,
        }
    }
    fn radio_status(&self) -> Option<crate::radio::Status> {
        self.radio_on.borrow().clone()
    }
    fn radio_favourites(&self) -> Vec<crate::radio::Station> {
        self.radio_favs.borrow().clone()
    }
    fn news_source(&self) -> Option<crate::radio::news::Source> {
        self.news.borrow().clone()
    }
    fn radio_do(&self, c: crate::radio::Command) {
        if let crate::radio::Command::NewsSource(s) = &c {
            *self.news.borrow_mut() = Some(s.clone());
        }
        let after = crate::panel::radio_ops::favourites_after(&self.radio_favs.borrow(), &c);
        if let Some(v) = after {
            *self.radio_favs.borrow_mut() = v;
        }
        self.radio_cmds.borrow_mut().push(c);
    }
    fn radio_search(&self, id: &str, _q: &str) -> bool {
        let mut s = self.radio_searches.borrow_mut();
        let Some(r) = s.start(id, std::time::Instant::now()) else {
            return false;
        };
        if let Some(a) = self.radio_answer.borrow().as_ref() {
            s.answer(r, a);
        }
        true
    }
    fn radio_search_state(&self, id: &str) -> crate::panel::radio_ops::Search {
        self.radio_searches
            .borrow()
            .state(id, std::time::Instant::now())
    }
    fn radio_enabled(&self) -> bool {
        self.radio_enabled.get()
    }
    fn radio_refused(&self) -> Option<&'static str> {
        self.radio_refused.get()
    }
    fn sounds_enabled(&self) -> bool {
        self.sounds_enabled.get()
    }
    fn sounds_status(&self) -> crate::sounds::Status {
        self.sounds.borrow().clone()
    }
    fn sounds_do(&self, c: crate::sounds::Command) {
        let after = crate::panel::sounds_ops::status_after(&self.sounds.borrow(), &c);
        if let Some(v) = after {
            *self.sounds.borrow_mut() = v;
        }
        self.sounds_cmds.borrow_mut().push(c);
    }
}

fn host(name: &str) -> Host {
    Host {
        model: FakeHost::new(name),
        on: Cell::new(true),
        can: Cell::new(true),
        asked: RefCell::new(Vec::new()),
        lists: RefCell::new(vec![ShopList {
            entity: "todo.shopping".into(),
            name: "Shopping".into(),
            items: vec![("u1".into(), "Bread".into()), ("u2".into(), "Milk".into())],
        }]),
        calls: RefCell::new(Vec::new()),
        searches: RefCell::new(Default::default()),
        notes: RefCell::new(Some(vec![(1, "Water the plants".into())])),
        remote_on: Cell::new(false),
        remote_confirm: Cell::new(false),
        remote_can_ask: Cell::new(true),
        remote_asks: RefCell::new(Vec::new()),
        hidden: Cell::new(None),
        touches: RefCell::new(Vec::new()),
        signs: RefCell::new(Vec::new()),
        board: RefCell::new(Default::default()),
        radio_favs: RefCell::new(Vec::new()),
        radio_on: RefCell::new(None),
        news: RefCell::new(None),
        radio_cmds: RefCell::new(Vec::new()),
        radio_searches: RefCell::new(Default::default()),
        radio_answer: RefCell::new(None),
        radio_enabled: Cell::new(true),
        radio_refused: Cell::new(None),
        sounds: RefCell::new(crate::ui::screen::samples::sounds_status(false)),
        sounds_cmds: RefCell::new(Vec::new()),
        sounds_enabled: Cell::new(true),
    }
}

use crate::panel::sessions::tests::t as at;

/// Random bytes that never repeat over a test run (a fresh counter would hand two devices
/// the same token).
fn rng(out: &mut [u8]) -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    for chunk in out.chunks_mut(8) {
        let n = N
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        chunk.copy_from_slice(&n.to_le_bytes()[..chunk.len()]);
    }
    true
}

fn call(h: &Host, s: &mut Sessions, req: Value) -> Value {
    handle(h, s, &req, at(0), &mut rng)
}

/// A device let in through the screen's dialog: (token).
fn pair(h: &Host, s: &mut Sessions) -> String {
    let r = call(
        h,
        s,
        json!({"op": "pair.request", "peer": "192.0.2.24",
            "agent": {"browser": "Chrome", "os": "macOS"}}),
    );
    let id = r["id"].as_str().unwrap().to_string();
    assert_eq!(
        h.asked.borrow().last().unwrap(),
        r["code"].as_str().unwrap()
    );
    let waiting = s.waiting().unwrap().id.clone();
    s.answer(&waiting, true, at(0), &mut rng);
    let st = call(h, s, json!({"op": "pair.status", "id": id}));
    assert_eq!(st["status"], "allowed");
    st["token"].as_str().unwrap().to_string()
}

/// Every op the panel knows.
const SESSION_OPS: &[&str] = &[
    "schema",
    "state",
    "set",
    "shopping.list",
    "shopping.add",
    "shopping.done",
    "shopping.remove",
    "sessions.list",
    "sessions.revoke",
    "widgets.get",
    "widgets.order",
    "search.start",
    "search.status",
    "quotes.add",
    "quotes.remove",
    "quotes.move",
    "cities.add",
    "cities.remove",
    "cities.move",
    "sensors.add",
    "sensors.remove",
    "sensors.move",
    "player.set",
    "people.set",
    "notes.list",
    "notes.add",
    "notes.edit",
    "notes.remove",
    "widgets.samples",
    "widgets.showing",
    "undo",
    "radio.add",
    "radio.remove",
    "radio.move",
    "radio.play",
    "radio.stop",
    "radio.status",
    "sounds.status",
    "sounds.order",
    "sounds.level",
    "board.get",
    "board.set",
    "board.page.add",
    "board.page.remove",
    "board.page.name",
    "board.page.order",
    "board.widget.add",
    "board.widget.remove",
    "board.widget.name",
    "board.search",
    "board.icons",
    "board.undo",
    "screen.status",
    "screen.start",
    "screen.frame",
    "screen.input",
    "screen.home",
    "screen.stop",
    "session.end",
];

#[test]
fn without_a_session_only_pairing_passes() {
    let h = host("nosession");
    let mut s = Sessions::default();
    let hello = call(&h, &mut s, json!({"op": "hello"}));
    assert_eq!(
        hello,
        json!({"ok": true, "name": "Alfred", "on": true, "session": false})
    );
    for op in SESSION_OPS {
        for token in ["", "abc", &"f".repeat(64)] {
            let r = call(
                &h,
                &mut s,
                json!({"op": op, "token": token, "key": "home_compact",
                    "value": true, "list": "todo.shopping", "uid": "u1", "text": "x"}),
            );
            assert_eq!(r, json!({"ok": false, "error": "no_session"}), "{op}");
        }
    }
    assert!(h.model.applied.borrow().is_empty());
    assert!(h.calls.borrow().is_empty());
    assert_eq!(
        call(&h, &mut s, json!({"op": "shell", "token": ""}))["error"],
        "no_session"
    );
    // Revoked: nothing either.
    let t = pair(&h, &mut s);
    assert_eq!(
        call(&h, &mut s, json!({"op": "hello", "token": t}))["session"],
        true
    );
    let id = s.list(at(0))[0].id().to_string();
    assert!(s.revoke(&id));
    let r = call(
        &h,
        &mut s,
        json!({"op": "set", "token": t, "key": "home_compact", "value": true}),
    );
    assert_eq!(r["error"], "no_session");
}

#[test]
fn off_answers_off() {
    let h = host("off");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    h.on.set(false);
    for op in ["pair.request", "pair.qr", "pair.status", "state", "set"] {
        assert_eq!(
            call(&h, &mut s, json!({"op": op, "token": t}))["error"],
            "off"
        );
    }
    assert_eq!(
        call(&h, &mut s, json!({"op": "hello", "token": t}))["session"],
        false
    );
    assert_eq!(call(&h, &mut s, json!({"op": "strings"}))["ok"], true);
    // Switching off keeps the devices.
    h.on.set(true);
    assert_eq!(
        call(&h, &mut s, json!({"op": "hello", "token": t}))["session"],
        true
    );
}

#[test]
fn settings_and_shopping_with_a_session() {
    let h = host("ops");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let r = call(
        &h,
        &mut s,
        json!({"op": "set", "token": t, "key": "home_compact", "value": true}),
    );
    assert_eq!(r["values"]["home_compact"], true);
    assert_eq!(
        h.model.applied.borrow().last(),
        Some(&model::Change::HomeCompact(true))
    );
    let r = call(
        &h,
        &mut s,
        json!({"op": "set", "token": t, "key": "update_prerelease", "value": true}),
    );
    assert_eq!(r["error"], "unknown_key");
    let r = call(
        &h,
        &mut s,
        json!({"op": "set", "token": t, "key": "volume", "value": 7}),
    );
    assert_eq!(r["error"], "invalid");
    let schema = call(
        &h,
        &mut s,
        json!({"op": "schema", "token": t, "lang": ["it-IT", "en"]}),
    );
    assert_eq!(schema["groups"][2]["label"], "Schermo");
    let r = call(
        &h,
        &mut s,
        json!({"op": "shopping.add", "token": t, "list": "todo.shopping",
            "text": "  Eggs  "}),
    );
    assert_eq!(r["ok"], true);
    for (list, text) in [
        ("todo.other", "x"),
        ("todo.shopping", ""),
        ("todo.shopping", "a\nb"),
    ] {
        let r = call(
            &h,
            &mut s,
            json!({"op": "shopping.add", "token": t, "list": list, "text": text}),
        );
        assert_eq!(r["error"], "invalid");
    }
    let long = "x".repeat(MAX_ITEM + 1);
    let r = call(
        &h,
        &mut s,
        json!({"op": "shopping.add", "token": t, "list": "todo.shopping", "text": long}),
    );
    assert_eq!(r["error"], "invalid");
    let r = call(
        &h,
        &mut s,
        json!({"op": "shopping.done", "token": t, "list": "todo.shopping", "uid": "u1"}),
    );
    assert_eq!(
        r["lists"][0]["items"],
        json!([{"uid": "u2", "text": "Milk"}])
    );
    let r = call(
        &h,
        &mut s,
        json!({"op": "shopping.remove", "token": t, "list": "todo.shopping", "uid": "u1"}),
    );
    assert_eq!(r["error"], "invalid");
    call(
        &h,
        &mut s,
        json!({"op": "shopping.remove", "token": t, "list": "todo.shopping", "uid": "u2"}),
    );
    assert_eq!(
        *h.calls.borrow(),
        [
            "add todo.shopping Eggs",
            "done todo.shopping u1",
            "remove todo.shopping u2"
        ]
    );
    // The devices: this one marked, revoked by id, then logged out.
    let list = call(&h, &mut s, json!({"op": "sessions.list", "token": t}));
    assert_eq!(list["sessions"][0]["current"], true);
    assert_eq!(list["sessions"][0]["browser"], "Chrome");
    let r = call(&h, &mut s, json!({"op": "session.end", "token": t}));
    assert_eq!(r["ok"], true);
    assert_eq!(
        call(&h, &mut s, json!({"op": "state", "token": t}))["error"],
        "no_session"
    );
}

/// The pages as the screen draws them, in every answer that changes them; the rows a search
/// will become; a removal put back once, by the device that made it, within 15 s.
#[test]
fn previews_rows_and_undo() {
    let h = host("previews");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let w = call(
        &h,
        &mut s,
        json!({"op": "widgets.get", "token": t, "lang": ["it"]}),
    );
    let pages = w["pages"].as_array().unwrap();
    assert_eq!(pages.len(), crate::ui::widgets::Kind::ALL.len());
    let page = |w: &Value, k: &str| -> Value {
        w["pages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["kind"] == k)
            .cloned()
            .unwrap()
    };
    assert_eq!(page(&w, "next")["label"], "Prossimi");
    // The host's own note, as the screen writes it.
    let notes = page(&w, "notes");
    assert_eq!(
        notes["model"]["windows"][0]["rows"][0]["text"],
        "Water the plants"
    );
    assert_eq!(notes["model"]["sample"], false);
    // Nothing chosen: no page; what to check shows an example.
    assert_eq!(page(&w, "quotes")["model"], Value::Null);
    assert_eq!(page(&w, "check")["model"]["sample"], true);
    // The weather (an example here): its big block and the next hours under it.
    let weather = &page(&w, "weather")["model"];
    assert_eq!(weather["layout"], "weather");
    // The hour is the sample's in the machine's own time zone (CI runs in UTC).
    let label = weather["hero"]["label"].as_str().unwrap();
    assert!(
        label.starts_with("Nuvoloso, pioggia dalle ") && label.ends_with(":00"),
        "{label}"
    );
    assert_eq!(weather["hero"]["range"], "Oggi tra 8° e 15°");
    assert_eq!(weather["windows"][0]["rows"].as_array().unwrap().len(), 4);
    // A quote added: its row waits for the data.
    let r = call(
        &h,
        &mut s,
        json!({"op": "search.start", "token": t, "what": "quote", "q": "Apple"}),
    );
    let id = r["id"].as_str().unwrap().to_string();
    let st = call(
        &h,
        &mut s,
        json!({"op": "search.status", "token": t, "id": id}),
    );
    assert_eq!(st["rows"], true);
    assert_eq!(
        st["hits"][0]["row"],
        json!({"right": "189.20 $", "curve": [0.0, 1.0]})
    );
    let r = call(
        &h,
        &mut s,
        json!({"op": "quotes.add", "token": t, "search": id, "ref": "yahoo:AAPL"}),
    );
    let q = page(&r, "quotes");
    assert_eq!(
        q["model"]["windows"][0]["rows"][0],
        json!({"text": "Apple", "right": "…", "wait": true})
    );
    assert_eq!(q["status"], "1 chosen · Yahoo Finance, CoinGecko");
    // Removed, then put back where it was; only once.
    let r = call(
        &h,
        &mut s,
        json!({"op": "quotes.remove", "token": t, "ref": "yahoo:AAPL"}),
    );
    assert_eq!(
        (r["undo"].clone(), r["lists"]["quotes"].clone()),
        (json!(true), json!([]))
    );
    let r = call(&h, &mut s, json!({"op": "undo", "token": t}));
    assert_eq!(r["lists"]["quotes"][0]["ref"], "yahoo:AAPL");
    assert_eq!(
        call(&h, &mut s, json!({"op": "undo", "token": t}))["error"],
        "invalid"
    );
    // Another device cannot put back what this one removed; nor after 15 s.
    let r = call(
        &h,
        &mut s,
        json!({"op": "quotes.remove", "token": t, "ref": "yahoo:AAPL"}),
    );
    assert_eq!(r["undo"], true);
    let qr = s.ticket(at(0), &mut rng).unwrap().to_string();
    let other = call(
        &h,
        &mut s,
        json!({"op": "pair.qr", "ticket": qr, "peer": "192.0.2.30"}),
    )["token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        call(&h, &mut s, json!({"op": "undo", "token": other}))["error"],
        "invalid"
    );
    let late = handle(
        &h,
        &mut s,
        &json!({"op": "undo", "token": t}),
        at(16),
        &mut rng,
    );
    assert_eq!(late["error"], "invalid");
    assert_eq!(late.get("quotes"), None);
    // The gallery: an example of every kind.
    let g = call(
        &h,
        &mut s,
        json!({"op": "widgets.samples", "token": t, "lang": ["en"]}),
    );
    let kinds: Vec<&str> = g["samples"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.len(), crate::ui::widgets::Kind::ALL.len());
    assert!(
        g["samples"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["model"]["sample"] == true)
    );
}

/// Several pages of a kind: another markets' page added (on, empty, at the end of the turn),
/// its own list edited, moved in the turn, named, removed and put back with Undo; the
/// first page untouched all along; at most MAX_SAME of a kind, and only of the kinds that
/// repeat.
#[test]
fn several_pages_of_a_kind() {
    let h = host("several");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let q = |h: &Host, s: &mut Sessions, v: Value| call(h, s, v);
    // Apple on the first page.
    let r = q(
        &h,
        &mut s,
        json!({"op": "search.start", "token": t, "what": "quote", "q": "Apple"}),
    );
    let id = r["id"].as_str().unwrap().to_string();
    let r = q(
        &h,
        &mut s,
        json!({"op": "quotes.add", "token": t, "search": id, "ref": "yahoo:AAPL"}),
    );
    assert_eq!(r["lists"]["quotes"][0]["ref"], "yahoo:AAPL");
    assert!(
        r["more"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["kind"] == "quotes")
    );
    for bad in ["next", "weather", "stocks", ""] {
        let r = q(
            &h,
            &mut s,
            json!({"op": "widgets.add", "token": t, "kind": bad}),
        );
        assert_eq!(r["error"], "invalid", "{bad}");
    }
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.add", "token": t, "kind": "quotes"}),
    );
    assert_eq!(r["added"], "quotes-2");
    assert_eq!(r["lists"]["quotes-2"], json!([]));
    let p2 = r["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "quotes-2")
        .unwrap()
        .clone();
    assert_eq!(
        (p2["kind"].as_str(), p2["n"].as_u64(), p2["on"].as_bool()),
        (Some("quotes"), Some(2), Some(true))
    );
    assert_eq!(p2["label"], "Markets 2");
    assert_eq!(
        h.model.settings.widgets().0.last().map(|p| p.key()),
        Some("quotes-2".into())
    );
    // Its own list: Apple there too (the feeds fetch it once), the first page unchanged.
    let r = q(
        &h,
        &mut s,
        json!({"op": "quotes.add", "token": t, "search": id, "ref": "yahoo:AAPL", "page": "quotes-2"}),
    );
    assert_eq!(r["lists"]["quotes-2"][0]["ref"], "yahoo:AAPL");
    assert_eq!(r["lists"]["quotes"].as_array().unwrap().len(), 1);
    assert_eq!(h.model.settings.quotes().union(|q| q.key()).len(), 1);
    // A page that is not one of the turn, or of another kind: invalid.
    for page in ["quotes-3", "cities", "quotes-9", "x"] {
        let r = q(
            &h,
            &mut s,
            json!({"op": "quotes.remove", "token": t, "ref": "yahoo:AAPL", "page": page}),
        );
        assert_eq!(r["error"], "invalid", "{page}");
    }
    // Its own place in the turn.
    let order: Vec<String> = r["order"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_string())
        .collect();
    let mut moved = order.clone();
    let i = moved.iter().position(|x| x == "quotes-2").unwrap();
    let x = moved.remove(i);
    moved.insert(0, x);
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.order", "token": t, "order": moved}),
    );
    assert_eq!(r["order"][0]["id"], "quotes-2");
    // The old order (without it) is not every page any more.
    let without: Vec<&String> = order.iter().filter(|x| *x != "quotes-2").collect();
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.order", "token": t, "order": without}),
    );
    assert_eq!(r["error"], "invalid");
    // A name, cleaned; too long is refused; "" gives the usual one back.
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.name", "token": t, "page": "quotes-2", "name": " Crypto\n"}),
    );
    assert_eq!(r["order"][0]["label"], "Crypto");
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.name", "token": t, "page": "quotes-2", "name": "x".repeat(40)}),
    );
    assert_eq!(r["error"], "invalid");
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.name", "token": t, "page": "next", "name": "x"}),
    );
    assert_eq!(r["error"], "invalid");
    // Removed with its list and its name; Undo puts it back where it was.
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.remove", "token": t, "page": "quotes"}),
    );
    assert_eq!(r["error"], "invalid", "the first page is only turned off");
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.remove", "token": t, "page": "quotes-2"}),
    );
    assert_eq!(r["undo"], true);
    assert!(r["lists"].get("quotes-2").is_none());
    assert!(!h.model.settings.widget_order().iter().any(|p| p.n == 2));
    let file = std::fs::read_to_string(&h.model.settings.path).unwrap();
    assert!(!file.contains("quotes-2"), "{file}");
    let r = q(&h, &mut s, json!({"op": "undo", "token": t}));
    assert_eq!(r["order"][0]["id"], "quotes-2");
    assert_eq!(r["order"][0]["label"], "Crypto");
    assert_eq!(r["order"][0]["on"], true);
    assert_eq!(r["lists"]["quotes-2"][0]["ref"], "yahoo:AAPL");
    // At most four markets' pages.
    for n in 3..=4 {
        let r = q(
            &h,
            &mut s,
            json!({"op": "widgets.add", "token": t, "kind": "quotes"}),
        );
        assert_eq!(r["added"], format!("quotes-{n}"));
    }
    let r = q(
        &h,
        &mut s,
        json!({"op": "widgets.add", "token": t, "kind": "quotes"}),
    );
    assert_eq!(r["error"], "list_full");
    let r = q(&h, &mut s, json!({"op": "widgets.get", "token": t}));
    assert!(
        !r["more"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["kind"] == "quotes")
    );
    // The first page as it was.
    assert_eq!(h.model.settings.quotes().get(1).len(), 1);
}

/// The widget's ops: the order, a search, adding only one of its own hits, the limits.
#[test]
fn widgets_from_the_browser() {
    let h = host("widgets");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let w = call(
        &h,
        &mut s,
        json!({"op": "widgets.get", "token": t, "lang": ["it"]}),
    );
    assert_eq!(
        w["order"][0],
        json!({"id": "next", "kind": "next", "on": true, "label": "Prossimi"})
    );
    assert_eq!(w["pages"][0]["kind"], "next");
    assert_eq!(w["order"][12]["on"], false);
    assert_eq!(w["lists"]["quotes"], json!([]));
    assert_eq!(w["limits"]["quotes"], 8);
    // The order: a permutation of every page, nothing else.
    let mut order: Vec<&str> = crate::ui::widgets::Kind::ALL
        .iter()
        .map(|k| k.key())
        .collect();
    order.reverse();
    let r = call(
        &h,
        &mut s,
        json!({"op": "widgets.order", "token": t, "order": order}),
    );
    assert_eq!(r["order"][0]["kind"], "custom");
    for bad in [
        json!(["next"]),
        json!(["next", "next"]),
        json!("next"),
        json!([
            "next", "quotes", "weather", "cities", "shopping", "notes", "sensors", "check",
            "playing", "stocks"
        ]),
    ] {
        let r = call(
            &h,
            &mut s,
            json!({"op": "widgets.order", "token": t, "order": bad}),
        );
        assert_eq!(r["error"], "invalid", "{bad}");
    }
    // A search, then its hit added: the name is the body's (cleaned), not the browser's.
    for bad in ["", "a\nb", "<b>", &"x".repeat(41)] {
        let r = call(
            &h,
            &mut s,
            json!({"op": "search.start", "token": t, "what": "quote", "q": bad}),
        );
        assert_eq!(r["error"], "invalid", "{bad}");
    }
    let r = call(
        &h,
        &mut s,
        json!({"op": "search.start", "token": t, "what": "stock", "q": "x"}),
    );
    assert_eq!(r["error"], "invalid");
    let r = call(
        &h,
        &mut s,
        json!({"op": "search.start", "token": t, "what": "quote", "q": "Apple"}),
    );
    let id = r["id"].as_str().unwrap().to_string();
    assert_eq!(id.len(), 32);
    let st = call(
        &h,
        &mut s,
        json!({"op": "search.status", "token": t, "id": id}),
    );
    assert_eq!(st["status"], "done");
    assert_eq!(st["hits"][0]["ref"], "yahoo:AAPL");
    // Not one of its hits, or another search: invalid.
    for (search, r#ref) in [(id.as_str(), "yahoo:MSFT"), ("feed", "yahoo:AAPL")] {
        let r = call(
            &h,
            &mut s,
            json!({"op": "quotes.add", "token": t, "search": search, "ref": r#ref}),
        );
        assert_eq!(r["error"], "invalid");
    }
    let r = call(
        &h,
        &mut s,
        json!({"op": "cities.add", "token": t, "search": id, "ref": "yahoo:AAPL"}),
    );
    assert_eq!(r["error"], "invalid", "a markets' search adds no city");
    let r = call(
        &h,
        &mut s,
        json!({"op": "quotes.add", "token": t, "search": id, "ref": "yahoo:AAPL",
                                        "name": "<img src=x onerror=alert(1)>"}),
    );
    assert_eq!(
        r["lists"]["quotes"],
        json!([{"ref": "yahoo:AAPL", "name": "Apple", "detail": "AAPL"}])
    );
    let r = call(
        &h,
        &mut s,
        json!({"op": "quotes.add", "token": t, "search": id, "ref": "yahoo:AAPL"}),
    );
    assert_eq!(r["error"], "exists");
    assert!(
        matches!(h.model.applied.borrow().last(), Some(model::Change::Quotes(1, q)) if q.len() == 1)
    );
    // Too soon after the last one; another device's search is not this one's.
    let r = call(
        &h,
        &mut s,
        json!({"op": "search.start", "token": t, "what": "city", "q": "Berlin"}),
    );
    assert_eq!(r["error"], "search_wait");
    let qr = s.ticket(at(0), &mut rng).unwrap().to_string();
    let other = call(
        &h,
        &mut s,
        json!({"op": "pair.qr", "ticket": qr, "peer": "192.0.2.31"}),
    )["token"]
        .as_str()
        .unwrap()
        .to_string();
    let st = call(
        &h,
        &mut s,
        json!({"op": "search.status", "token": other, "id": id}),
    );
    assert_eq!(st["error"], "invalid");
    // Moved and removed by ref.
    let r = call(
        &h,
        &mut s,
        json!({"op": "quotes.move", "token": t, "ref": "yahoo:AAPL", "to": 3}),
    );
    assert_eq!(r["error"], "invalid");
    let r = call(
        &h,
        &mut s,
        json!({"op": "quotes.remove", "token": t, "ref": "yahoo:AAPL"}),
    );
    assert_eq!(r["lists"]["quotes"], json!([]));
    let r = call(
        &h,
        &mut s,
        json!({"op": "quotes.remove", "token": t, "ref": "yahoo:AAPL"}),
    );
    assert_eq!(r["error"], "invalid");
    // The coins' currency is a setting of the panel.
    let r = call(
        &h,
        &mut s,
        json!({"op": "set", "token": t, "key": "widgets_currency", "value": "chf"}),
    );
    assert_eq!(r["values"]["widgets_currency"], "chf");
}

/// Home Assistant's entities: only through a search of the catalogue (never a lock, an
/// alarm, a camera), the player set and cleared, the people from the catalogue only.
#[test]
fn home_assistant_entities_from_the_browser() {
    let h = host("ha-entities");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let w = call(&h, &mut s, json!({"op": "widgets.get", "token": t}));
    assert_eq!(w["ha"], true);
    assert_eq!(w["people"]["all"].as_array().unwrap().len(), 2);
    // The page on the screen now (the panel's green dot), also alone.
    assert_eq!(w["showing"], "quotes");
    let only = call(&h, &mut s, json!({"op": "widgets.showing", "token": t}));
    assert_eq!(only, json!({"ok": true, "showing": "quotes"}));
    let a = w.to_string();
    for bad in [
        "lock.",
        "alarm_control_panel",
        "camera.",
        "device_tracker",
        "latitude",
    ] {
        assert!(!a.contains(bad), "{bad} in {a}");
    }
    let r = call(
        &h,
        &mut s,
        json!({"op": "search.start", "token": t, "what": "sensor", "q": "lock"}),
    );
    let st = call(
        &h,
        &mut s,
        json!({"op": "search.status", "token": t, "id": r["id"]}),
    );
    assert_eq!(st["hits"], json!([]));
    let mut at_s = 10;
    let mut search = |h: &Host, s: &mut Sessions, what: &str, q: &str| -> String {
        at_s += 3;
        let r = handle(
            h,
            s,
            &json!({"op": "search.start", "token": t, "what": what, "q": q}),
            at(at_s),
            &mut rng,
        );
        r["id"].as_str().unwrap().to_string()
    };
    let id = search(&h, &mut s, "sensor", "outdoor");
    let r = call(
        &h,
        &mut s,
        json!({"op": "sensors.add", "token": t, "search": id,
                                        "ref": "sensor.outdoor_temperature"}),
    );
    assert_eq!(
        r["lists"]["sensors"],
        json!([{"ref": "sensor.outdoor_temperature", "name": "Outdoor temperature", "detail": "°C"}])
    );
    let r = call(
        &h,
        &mut s,
        json!({"op": "sensors.add", "token": t, "search": id, "ref": "lock.front"}),
    );
    assert_eq!(r["error"], "invalid");
    let id = search(&h, &mut s, "player", "speaker");
    let r = call(
        &h,
        &mut s,
        json!({"op": "player.set", "token": t, "search": id, "ref": "media_player.speaker"}),
    );
    assert_eq!(r["player"]["name"], "Speaker");
    let r = call(
        &h,
        &mut s,
        json!({"op": "player.set", "token": t, "ref": ""}),
    );
    assert_eq!(r["player"], Value::Null);
    let r = call(
        &h,
        &mut s,
        json!({"op": "people.set", "token": t, "refs": ["person.bob"]}),
    );
    assert_eq!(r["people"]["chosen"], json!(["person.bob"]));
    for bad in [
        json!(["device_tracker.phone_one"]),
        json!(["person.zed"]),
        json!("person.bob"),
    ] {
        let r = call(
            &h,
            &mut s,
            json!({"op": "people.set", "token": t, "refs": bad}),
        );
        assert_eq!(r["error"], "invalid", "{bad}");
    }
    let r = call(
        &h,
        &mut s,
        json!({"op": "sensors.remove", "token": t, "ref": "sensor.outdoor_temperature"}),
    );
    assert_eq!(r["lists"]["sensors"], json!([]));
    let r = call(
        &h,
        &mut s,
        json!({"op": "set", "token": t, "key": "check_openings", "value": false}),
    );
    assert_eq!(r["values"]["check_openings"], false);
    assert!(!h.model.settings.widget_ha().openings);
}

#[test]
fn notes_from_the_browser() {
    let h = host("notes");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let r = call(&h, &mut s, json!({"op": "notes.list", "token": t}));
    assert_eq!(r["notes"], json!([{"id": 1, "text": "Water the plants"}]));
    assert_eq!(
        call(
            &h,
            &mut s,
            json!({"op": "notes.add", "token": t, "text": " Pizza\ntonight "})
        )["ok"],
        true
    );
    assert_eq!(
        call(
            &h,
            &mut s,
            json!({"op": "notes.edit", "token": t, "id": 1, "text": "Water the basil"})
        )["ok"],
        true
    );
    assert_eq!(
        call(
            &h,
            &mut s,
            json!({"op": "notes.edit", "token": t, "id": 9, "text": "x"})
        )["error"],
        "invalid"
    );
    assert_eq!(
        call(
            &h,
            &mut s,
            json!({"op": "notes.remove", "token": t, "id": 9})
        )["error"],
        "invalid"
    );
    assert_eq!(
        call(
            &h,
            &mut s,
            json!({"op": "notes.remove", "token": t, "id": 1})
        )["ok"],
        true
    );
    assert_eq!(
        call(
            &h,
            &mut s,
            json!({"op": "notes.add", "token": t, "text": "x".repeat(281)})
        )["error"],
        "invalid"
    );
    assert_eq!(
        *h.calls.borrow(),
        [
            "note add Pizza tonight",
            "note edit 1 Water the basil",
            "note remove 1"
        ]
    );
    *h.notes.borrow_mut() = Some((0..20).map(|i| (i, format!("n{i}"))).collect());
    assert_eq!(
        call(
            &h,
            &mut s,
            json!({"op": "notes.add", "token": t, "text": "one more"})
        )["error"],
        "list_full"
    );
    *h.notes.borrow_mut() = None;
    assert_eq!(
        call(&h, &mut s, json!({"op": "notes.list", "token": t}))["error"],
        "no_brain"
    );
}

fn station(n: u32) -> crate::radio::Station {
    crate::radio::Station {
        uuid: format!("0a1b2c3d-0000-4000-8000-{n:012}"),
        name: format!("Station {n}"),
        url: format!("https://radio.example/{n}"),
        codec: "MP3".into(),
        bitrate: 128,
        tags: vec!["jazz".into(), "lounge".into()],
        country: String::new(),
    }
}

/// The background sounds from the browser: their order (a permutation of the sounds there
/// are, nothing else) and their levels reach the sounds as the screen's own commands, the
/// preview and the list follow at once; the credits of the recordings; `[sounds] enabled =
/// false` refuses everything.
#[test]
fn the_sounds_from_the_browser() {
    use crate::sounds::Command;
    let h = host("sounds");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let clock = Cell::new(0);
    let go = |h: &Host, s: &mut Sessions, mut req: Value| {
        clock.set(clock.get() + 3);
        req["token"] = json!(t);
        handle(h, s, &req, at(clock.get()), &mut rng)
    };
    let r = go(&h, &mut s, json!({"op": "sounds.status"}));
    let snd = &r["sounds"];
    assert_eq!(snd["enabled"], true);
    assert_eq!(snd["pads"], 6);
    assert_eq!(snd["list"].as_array().unwrap().len(), 12);
    assert_eq!(
        snd["list"][0],
        json!({"key": "rain", "name": "Rain", "level": 70, "on": false})
    );
    assert_eq!(snd["credits"].as_array().unwrap().len(), 10);
    let rain = &snd["credits"][0];
    assert_eq!(
        (rain["author"].as_str(), rain["licence"].as_str()),
        (Some("alex36917"), Some("CC BY 4.0"))
    );
    // The rotation lists the Sounds page, with its preview.
    let w = go(&h, &mut s, json!({"op": "widgets.get"}));
    assert!(
        w["order"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["kind"] == "sounds"),
        "{w}"
    );
    assert_eq!(w["sounds"]["list"][0]["key"], "rain");
    let pads = |w: &Value| -> Vec<String> {
        let p = w["pages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["kind"] == "sounds")
            .cloned()
            .unwrap();
        p["model"]["windows"][0]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["note"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(pads(&w)[0], "rain");
    assert_eq!(pads(&w).len(), 6, "the widget's six");
    let sp = w["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "sounds")
        .cloned()
        .unwrap();
    assert_eq!(sp["model"]["layout"], "sounds");
    // A new order: the pads of the preview follow it at once.
    let mut keys: Vec<String> = snd["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["key"].as_str().unwrap().to_string())
        .collect();
    keys.reverse();
    let r = go(
        &h,
        &mut s,
        json!({"op": "sounds.order", "order": keys.clone()}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["sounds"]["list"][0]["key"], "pink-noise");
    assert_eq!(pads(&r)[..2], ["pink-noise", "white-noise"]);
    assert_eq!(
        h.sounds_cmds.borrow().last(),
        Some(&Command::Order(keys.clone()))
    );
    // Anything but a permutation of the sounds there are: refused, nothing sent.
    let n = h.sounds_cmds.borrow().len();
    let mut dup = keys.clone();
    dup[1] = dup[0].clone();
    let mut alien = keys.clone();
    alien[0] = "city".into();
    for bad in [
        json!(keys[..11]),
        json!(dup),
        json!(alien),
        json!([keys.clone(), vec!["x".to_string()]].concat()),
        json!("rain"),
        Value::Null,
    ] {
        let r = go(&h, &mut s, json!({"op": "sounds.order", "order": bad}));
        assert_eq!(r["error"], "invalid", "{bad}");
    }
    // A level: a sound there is, 0-100.
    let r = go(
        &h,
        &mut s,
        json!({"op": "sounds.level", "key": "storm", "level": 15}),
    );
    assert_eq!(r["ok"], true);
    let storm = r["sounds"]["list"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["key"] == "storm")
        .cloned()
        .unwrap();
    assert_eq!(storm["level"], 15);
    for (k, l) in [
        (json!("storm"), json!(101)),
        (json!("storm"), json!(-3)),
        (json!("storm"), json!("15")),
        (json!("city"), json!(15)),
        (Value::Null, json!(15)),
    ] {
        let r = go(
            &h,
            &mut s,
            json!({"op": "sounds.level", "key": k, "level": l}),
        );
        assert_eq!(r["error"], "invalid", "{k} {l}");
    }
    assert_eq!(h.sounds_cmds.borrow().len(), n + 1);
    // Off on this device: every request refused, nothing sent, no preview.
    h.sounds_enabled.set(false);
    for req in [
        json!({"op": "sounds.status"}),
        json!({"op": "sounds.order", "order": keys}),
        json!({"op": "sounds.level", "key": "storm", "level": 20}),
    ] {
        assert_eq!(go(&h, &mut s, req.clone())["error"], "sounds_off", "{req}");
    }
    assert_eq!(h.sounds_cmds.borrow().len(), n + 1);
    let w = go(&h, &mut s, json!({"op": "widgets.get"}));
    assert_eq!(w["sounds"]["enabled"], false);
    // Without a device let in: nothing.
    let r = handle(
        &h,
        &mut s,
        &json!({"op": "sounds.level", "key": "storm", "level": 20}),
        at(clock.get() + 3),
        &mut rng,
    );
    assert_eq!(r["error"], "no_session");
}

/// `[radio] enabled = false`: the panel hears so and every request is refused at once,
/// nothing reaches the radio (M3 of the review); a refusal that came after an answer is
/// in the next status (m12).
#[test]
fn the_radio_turned_off_and_refusals() {
    let h = host("radio-off");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let clock = Cell::new(0);
    let go = |h: &Host, s: &mut Sessions, mut req: Value| {
        clock.set(clock.get() + 3);
        req["token"] = json!(t);
        handle(h, s, &req, at(clock.get()), &mut rng)
    };
    let r = go(&h, &mut s, json!({"op": "radio.status"}));
    assert_eq!(
        (r["radio"]["enabled"].clone(), r["radio"]["refused"].clone()),
        (json!(true), Value::Null)
    );
    h.radio_refused.set(Some("list_full"));
    let r = go(&h, &mut s, json!({"op": "radio.status"}));
    assert_eq!(r["radio"]["refused"], "list_full");
    h.radio_refused.set(None);
    h.radio_enabled.set(false);
    let w = go(&h, &mut s, json!({"op": "widgets.get"}));
    assert_eq!(w["radio"]["enabled"], false, "{w}");
    for req in [
        json!({"op": "radio.status"}),
        json!({"op": "radio.add", "url": "https://radio.example/x"}),
        json!({"op": "radio.play", "url": "https://radio.example/x"}),
        json!({"op": "radio.stop"}),
        json!({"op": "radio.remove", "ref": "x"}),
        json!({"op": "radio.move", "ref": "x", "to": 0}),
        json!({"op": "search.start", "what": "radio", "q": "jazz"}),
    ] {
        let r = go(&h, &mut s, req.clone());
        assert_eq!(r["error"], "radio_off", "{req}: {r}");
    }
    assert!(h.radio_cmds.borrow().is_empty());
    assert!(h.radio_favs.borrow().is_empty());
}

/// The news from the browser: no source (a language with none), one of the list, a feed by its
/// address, Listen; a wrong one is refused and changes nothing.
#[test]
fn the_news_from_the_browser() {
    use crate::radio::{Command, PlayState, Station, Status};
    let h = host("news");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let clock = Cell::new(0);
    let go = |h: &Host, s: &mut Sessions, mut req: Value| {
        clock.set(clock.get() + 3);
        req["token"] = json!(t);
        handle(h, s, &req, at(clock.get()), &mut rng)
    };
    let r = go(&h, &mut s, json!({"op": "radio.status"}));
    assert_eq!(r["radio"]["news"]["source"], Value::Null);
    let list = r["radio"]["news"]["list"].as_array().unwrap().clone();
    assert!(list.len() > 5 && list.iter().all(|x| x["on"] == false));
    let r = go(&h, &mut s, json!({"op": "radio.news"}));
    assert_eq!(r["error"], "no_news_source");
    for (bad, why) in [
        (json!({"source": "builtin:gone"}), "invalid"),
        (json!({"source": "https://news.example/feed"}), "invalid"),
        (json!({"url": "file:///etc/passwd"}), "bad_address"),
        (json!({}), "bad_address"),
    ] {
        let mut req = bad.clone();
        req["op"] = json!("radio.news_set");
        assert_eq!(go(&h, &mut s, req)["error"], why, "{bad}");
    }
    assert!(h.radio_cmds.borrow().is_empty());
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.news_set", "source": "builtin:rds"}),
    );
    assert_eq!(r["radio"]["news"]["source"], "Giornale radio RDS");
    let url = "https://news.example/feed.xml";
    let r = go(&h, &mut s, json!({"op": "radio.news_set", "url": url}));
    let news = &r["radio"]["news"];
    assert_eq!(news["source"], "news.example");
    assert_eq!(
        (&news["list"][0]["key"], &news["list"][0]["on"]),
        (&json!(url), &json!(true))
    );
    assert_eq!(news["list"].as_array().unwrap().len(), list.len() + 1);
    h.radio_cmds.borrow_mut().clear();
    let r = go(&h, &mut s, json!({"op": "radio.news"}));
    assert_eq!(r["ok"], true);
    assert_eq!(h.radio_cmds.borrow()[..], [Command::News]);
    // On: said so; the bulletin cannot be played as a station.
    *h.radio_on.borrow_mut() = Some(Status {
        station: Station::from_url("https://news.example/9.mp3").unwrap(),
        state: PlayState::Playing,
        artist: String::new(),
        title: "Nine".into(),
        news: true,
        from: None,
    });
    let r = go(&h, &mut s, json!({"op": "radio.status"}));
    assert_eq!(r["radio"]["news"]["on"], true);
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.play", "ref": "https://news.example/9.mp3"}),
    );
    assert_eq!(r["error"], "invalid");
    h.radio_enabled.set(false);
    let r = go(&h, &mut s, json!({"op": "radio.news"}));
    assert_eq!(r["error"], "radio_off");
}

#[test]
fn the_radio_from_the_browser() {
    use crate::radio::{Command, DirError, PlayState, Status};
    let h = host("radio");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let clock = Cell::new(0);
    let go = |h: &Host, s: &mut Sessions, mut req: Value| {
        clock.set(clock.get() + 3);
        req["token"] = json!(t);
        handle(h, s, &req, at(clock.get()), &mut rng)
    };
    // Nothing yet: the radio off, no favourites, the limits.
    let r = go(&h, &mut s, json!({"op": "radio.status"}));
    assert_eq!(r["radio"]["status"], Value::Null);
    assert_eq!(r["radio"]["favourites"], json!([]));
    assert_eq!(r["radio"]["limits"]["favourites"], 24);
    let w = go(&h, &mut s, json!({"op": "widgets.get"}));
    assert_eq!(w["radio"]["favourites"], json!([]));
    // A search by name: checked words, an id, waiting, then the stations.
    for bad in ["", "a<b>", &"x".repeat(41), "a/b", "a\nb"] {
        let r = go(
            &h,
            &mut s,
            json!({"op": "search.start", "what": "radio", "q": bad}),
        );
        assert_eq!(r["error"], "invalid", "{bad}");
    }
    let r = go(
        &h,
        &mut s,
        json!({"op": "search.start", "what": "radio", "q": "Rock'n'Roll FM"}),
    );
    let id = r["id"].as_str().unwrap().to_string();
    let st = go(&h, &mut s, json!({"op": "search.status", "id": id}));
    assert_eq!(st["status"], "waiting");
    // Another one while it waits: busy (the directory answers one at a time).
    let r = go(
        &h,
        &mut s,
        json!({"op": "search.start", "what": "radio", "q": "jazz"}),
    );
    assert_eq!(r["error"], "search_busy");
    // Offline: the reason in words the panel says.
    let req = h
        .radio_searches
        .borrow()
        .state(&id, std::time::Instant::now());
    assert_eq!(req, crate::panel::radio_ops::Search::Waiting);
    *h.radio_searches.borrow_mut() = Default::default();
    *h.radio_answer.borrow_mut() = Some(Err(DirError::Unreachable("no route".into())));
    let r = go(
        &h,
        &mut s,
        json!({"op": "search.start", "what": "radio", "q": "jazz"}),
    );
    let off = r["id"].as_str().unwrap().to_string();
    let st = go(&h, &mut s, json!({"op": "search.status", "id": off}));
    assert_eq!(
        (st["status"].as_str(), st["why"].as_str()),
        (Some("failed"), Some("offline"))
    );
    *h.radio_answer.borrow_mut() = Some(Err(DirError::Busy));
    let r = go(
        &h,
        &mut s,
        json!({"op": "search.start", "what": "radio", "q": "jazz"}),
    );
    let busy = r["id"].as_str().unwrap().to_string();
    let st = go(&h, &mut s, json!({"op": "search.status", "id": busy}));
    assert_eq!(st["why"], "busy");
    *h.radio_answer.borrow_mut() = Some(Ok(vec![station(1), station(2), station(3)]));
    let r = go(
        &h,
        &mut s,
        json!({"op": "search.start", "what": "radio", "q": "jazz"}),
    );
    let id = r["id"].as_str().unwrap().to_string();
    let st = go(&h, &mut s, json!({"op": "search.status", "id": id}));
    assert_eq!(st["status"], "done");
    assert_eq!(st["hits"][0]["ref"], station(1).uuid);
    assert_eq!(st["hits"][0]["name"], "Station 1");
    assert_eq!(st["hits"][0]["detail"], "Jazz, lounge · MP3 128 kbps");
    // Add from the hits: the ref of this device's search only.
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.add", "search": id, "ref": station(1).uuid}),
    );
    assert_eq!(r["added"], station(1).uuid);
    assert_eq!(r["radio"]["favourites"][0]["name"], "Station 1");
    assert_eq!(r["radio"]["favourites"][0]["detail"], "Jazz, lounge");
    assert!(r["pages"].as_array().is_some());
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.add", "search": id, "ref": station(1).uuid}),
    );
    assert_eq!(r["error"], "exists");
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.add", "search": id, "ref": station(9).uuid}),
    );
    assert_eq!(r["error"], "invalid");
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.add", "search": "f".repeat(32), "ref": station(2).uuid}),
    );
    assert_eq!(r["error"], "invalid");
    go(
        &h,
        &mut s,
        json!({"op": "radio.add", "search": id, "ref": station(2).uuid}),
    );
    // By hand: http(s) only, a name cleaned, too long refused.
    for (url, e) in [
        ("ftp://radio.example/x", "bad_address"),
        ("file:///etc/passwd", "bad_address"),
        ("radio.example/x", "bad_address"),
        ("", "bad_address"),
    ] {
        let r = go(
            &h,
            &mut s,
            json!({"op": "radio.add", "url": url, "name": "X"}),
        );
        assert_eq!(r["error"], e, "{url}");
    }
    let long = format!("https://radio.example/{}", "a".repeat(600));
    assert_eq!(
        go(&h, &mut s, json!({"op": "radio.add", "url": long}))["error"],
        "invalid"
    );
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.add", "url": "https://radio.example/mine.mp3",
                                      "name": " My <b>own</b>\u{202e} "}),
    );
    assert_eq!(r["added"], "https://radio.example/mine.mp3");
    assert_eq!(r["radio"]["favourites"][2]["name"], "My <b>own</b>");
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.add", "url": "https://radio.example/bare"}),
    );
    assert_eq!(r["radio"]["favourites"][3]["name"], "radio.example");
    // Reorder, remove and undo.
    let key = |n: u32| station(n).uuid;
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.move", "ref": key(2), "to": 0}),
    );
    assert_eq!(r["radio"]["favourites"][0]["name"], "Station 2");
    for bad in [
        json!({"ref": key(2), "to": 4}),
        json!({"ref": key(9), "to": 0}),
        json!({"ref": key(2)}),
    ] {
        let mut q = bad.clone();
        q["op"] = json!("radio.move");
        assert_eq!(go(&h, &mut s, q)["error"], "invalid");
    }
    let r = go(&h, &mut s, json!({"op": "radio.remove", "ref": key(1)}));
    assert_eq!(r["undo"], true);
    assert_eq!(r["radio"]["favourites"].as_array().unwrap().len(), 3);
    assert_eq!(
        go(&h, &mut s, json!({"op": "radio.remove", "ref": key(1)}))["error"],
        "invalid"
    );
    let r = go(&h, &mut s, json!({"op": "undo"}));
    assert_eq!(
        r["radio"]["favourites"][1]["name"], "Station 1",
        "back where it was"
    );
    // Full: a clear word.
    *h.radio_favs.borrow_mut() = (100..124).map(station).collect();
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.add", "search": id, "ref": key(3)}),
    );
    assert_eq!(r["error"], "list_full");
    assert_eq!(
        go(
            &h,
            &mut s,
            json!({"op": "radio.add", "url": "https://radio.example/z"})
        )["error"],
        "list_full"
    );
    *h.radio_favs.borrow_mut() = vec![station(1)];
    // Listen on the device: a hit, a favourite, an address; never two in a second.
    h.radio_cmds.borrow_mut().clear();
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.play", "search": id, "ref": key(3)}),
    );
    assert_eq!(r["ok"], true);
    let r = go(&h, &mut s, json!({"op": "radio.play", "ref": key(1)}));
    assert_eq!(r["ok"], true);
    let r = go(
        &h,
        &mut s,
        json!({"op": "radio.play", "url": "https://radio.example/try"}),
    );
    assert_eq!(r["ok"], true);
    let now = handle(
        &h,
        &mut s,
        &json!({"op": "radio.play", "ref": key(1), "token": t}),
        at(clock.get()),
        &mut rng,
    );
    assert_eq!(now["error"], "slow_down");
    assert_eq!(
        go(&h, &mut s, json!({"op": "radio.play", "ref": key(7)}))["error"],
        "invalid"
    );
    assert_eq!(
        go(&h, &mut s, json!({"op": "radio.play", "url": "ftp://x"}))["error"],
        "bad_address"
    );
    assert_eq!(
        go(&h, &mut s, json!({"op": "radio.play"}))["error"],
        "bad_address"
    );
    let played: Vec<String> = h
        .radio_cmds
        .borrow()
        .iter()
        .map(|c| match c {
            Command::PlayStation(st) => st.url.clone(),
            c => format!("{c:?}"),
        })
        .collect();
    assert_eq!(
        played,
        [
            "https://radio.example/3",
            "https://radio.example/1",
            "https://radio.example/try"
        ]
    );
    // What plays, in the screen's words; stop.
    *h.radio_on.borrow_mut() = Some(Status {
        station: station(1),
        state: PlayState::Playing,
        artist: "Miles".into(),
        title: "Blue".into(),
        news: false,
        from: None,
    });
    let r = go(&h, &mut s, json!({"op": "radio.status"}));
    assert_eq!(
        r["radio"]["status"],
        json!({"ref": key(1), "name": "Station 1", "state": "playing",
                                                "aside": "On air", "line": "Blue · Miles"})
    );
    let r = go(&h, &mut s, json!({"op": "radio.stop"}));
    assert_eq!(r["ok"], true);
    assert_eq!(h.radio_cmds.borrow().last(), Some(&Command::Stop));
    // The preview: the radio's page drawn from the body's model.
    let w = go(&h, &mut s, json!({"op": "widgets.get"}));
    let p = w["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "radio")
        .cloned()
        .unwrap();
    assert_eq!(p["status"], "1 chosen · Radio Browser");
    let m = &p["model"];
    assert_eq!(m["layout"], "radio");
    assert_eq!(m["live"]["text"], "Station 1");
    assert_eq!(m["live"]["right"], "Blue · Miles");
    assert_eq!(m["live"]["note"], "playing");
    assert_eq!(m["windows"][0]["aside"], "On air");
    assert_eq!(m["windows"][0]["rows"][0]["trend"], 1, "the chip on air");
    // Off: the favourites as rows, nothing live.
    *h.radio_on.borrow_mut() = None;
    let w = go(&h, &mut s, json!({"op": "widgets.get"}));
    let p = w["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "radio")
        .cloned()
        .unwrap();
    assert_eq!(p["model"]["layout"], "rows");
    assert!(p["model"].get("live").is_none());
    assert_eq!(p["model"]["windows"][0]["rows"][0]["text"], "Station 1");
}

#[test]
fn languages() {
    let have = vec!["de".to_string(), "en".into(), "it".into()];
    assert_eq!(pick_language(&["it-IT".into(), "en".into()], &have), "it");
    assert_eq!(pick_language(&["fr".into(), "de-CH".into()], &have), "de");
    assert_eq!(pick_language(&["fr".into()], &have), "en");
    let h = host("strings");
    let mut s = Sessions::default();
    let r = call(&h, &mut s, json!({"op": "strings", "lang": ["it"]}));
    for k in STRING_KEYS {
        let v = r["strings"][k].as_str().unwrap();
        assert!(
            !v.is_empty() && v != *k,
            "{k} missing in it: {v:?} {}",
            r["lang"]
        );
    }
}

/// The panel builds `panel_empty_<kind>` and `panel_what_<kind>` from the widget's kind
/// (panel.js): every kind has both, sent to the panel and written in en and it.
#[test]
fn every_widget_kind_has_its_panel_words() {
    let repo = locale::repo_locales();
    for code in ["en", "it"] {
        let l = locale::load(&repo, code).unwrap();
        for kind in crate::ui::widgets::Kind::ALL {
            for k in [
                format!("panel_empty_{}", kind.key()),
                format!("panel_what_{}", kind.key()),
            ] {
                assert!(STRING_KEYS.contains(&k.as_str()), "{k} not sent");
                let v = l.text(&k);
                assert!(!v.is_empty() && v != k, "{k} missing in {code}");
            }
        }
    }
}

/// The canary: secrets of every kind put where the body keeps them; no answer to any op,
/// with or without a device let in, ever contains one.
#[test]
fn no_answer_ever_holds_a_secret() {
    let h = host("canary");
    let dir = h.model.dir.clone();
    std::fs::write(
            dir.join("ha-auth.json"),
            r#"{"access_token":"CANARY-ACCESS","refresh_token":"CANARY-REFRESH","client_id":"http://CANARY-URL/"}"#,
        )
        .unwrap();
    std::fs::write(
            dir.join("settings.toml"),
            "ha_url = \"http://CANARY-HA.example:8123\"\n[assistant]\nai = \"CANARY-AI\"\ntts = \"CANARY-TTS\"\n",
        )
        .unwrap();
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    // Another device's token must not show to this one either.
    let qr = s.ticket(at(0), &mut rng).unwrap().to_string();
    let other = call(
        &h,
        &mut s,
        json!({"op": "pair.qr", "ticket": qr, "peer": "192.0.2.30"}),
    )["token"]
        .as_str()
        .unwrap()
        .to_string();
    let mut secrets: Vec<String> = vec!["CANARY".into(), other.clone()];
    secrets.extend(s.list(at(0)).iter().map(|x| x.hash.clone()));
    let ops = ["hello", "strings", "pair.request", "pair.status", "pair.qr"]
        .iter()
        .chain(SESSION_OPS.iter())
        .chain(["nonsense"].iter());
    for op in ops {
        for tok in ["", t.as_str()] {
            for extra in [
                json!({}),
                json!({"key": "home_compact", "value": false}),
                json!({"key": "ha_url", "value": "x"}),
                json!({"list": "todo.shopping", "uid": "u1", "text": "Tea"}),
                json!({"id": "", "ticket": ""}),
                json!({"what": "quote", "q": "Apple", "order": ["next"], "ref": "yahoo:AAPL",
                           "search": "", "to": 0}),
            ] {
                let mut req = extra.clone();
                req["op"] = json!(op);
                req["token"] = json!(tok);
                req["peer"] = json!("192.0.2.40");
                let a = call(&h, &mut s, req).to_string();
                for secret in &secrets {
                    assert!(!a.contains(secret.as_str()), "{op}: {a}");
                }
            }
        }
    }
    // The other device is still in, and this one too (session.end was last, for "").
    assert!(s.check(&other, at(0)).is_some());
}

#[test]
fn the_remote_screen_only_when_switched_on_and_for_one_device() {
    let h = host("remote");
    let mut s = Sessions::default();
    let a = pair(&h, &mut s);
    s.skip_pause();
    let b = pair(&h, &mut s);
    let ask = |s: &mut Sessions, t: &str, op: &str, extra: Value| {
        let mut r = json!({"op": op, "token": t, "peer": "192.0.2.24"});
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        call(&h, s, r)
    };
    // Off on the device: nothing.
    assert_eq!(
        ask(&mut s, &a, "screen.start", json!({}))["error"],
        "screen_off"
    );
    assert_eq!(
        ask(&mut s, &a, "screen.frame", json!({}))["error"],
        "screen_ended"
    );
    h.remote_on.set(true);
    assert_eq!(ask(&mut s, &a, "screen.start", json!({}))["ok"], true);
    assert_eq!(
        h.signs.borrow().last().unwrap().as_deref(),
        Some("Chrome macOS")
    );
    // One at a time.
    assert_eq!(
        ask(&mut s, &b, "screen.start", json!({}))["error"],
        "screen_busy"
    );
    assert_eq!(
        ask(&mut s, &b, "screen.frame", json!({}))["error"],
        "screen_ended"
    );
    // The other device is told who is in control (as the sign says it), never where from.
    let st = ask(&mut s, &b, "screen.status", json!({}));
    assert_eq!(
        st,
        json!({"ok": true, "enabled": true, "confirm": false, "active": true, "mine": false,
                   "waiting": false, "by": {"browser": "Chrome", "os": "macOS"}})
    );
    assert!(!st.to_string().contains("192.0.2"));
    let st = ask(&mut s, &a, "screen.status", json!({}));
    assert_eq!(
        (st["mine"].clone(), st["by"].clone()),
        (json!(true), Value::Null)
    );
    // The frame, then nothing new for the same seq.
    let f = ask(&mut s, &a, "screen.frame", json!({"after": 0}));
    assert_eq!(f["seq"], 3);
    assert_eq!(f["jpeg"], "anBlZw==");
    assert!(f.get("token").is_none());
    assert_eq!(
        ask(&mut s, &a, "screen.frame", json!({"after": 3}))["same"],
        true
    );
    // Touches: checked whole, then passed on.
    let ev = json!({"events": [{"k": "d", "x": 0.5, "y": 0.5}, {"k": "u", "x": 0.5, "y": 0.5}]});
    assert_eq!(ask(&mut s, &a, "screen.input", ev.clone())["ok"], true);
    assert_eq!(h.touches.borrow().len(), 2);
    let bad = json!({"events": [{"k": "d", "x": 2, "y": 0.5}]});
    assert_eq!(ask(&mut s, &a, "screen.input", bad)["error"], "invalid");
    assert_eq!(
        ask(&mut s, &b, "screen.input", ev.clone())["error"],
        "screen_ended"
    );
    assert_eq!(h.touches.borrow().len(), 2);
    // A private page: no picture, no touch.
    h.hidden.set(Some("camera"));
    assert_eq!(
        ask(&mut s, &a, "screen.frame", json!({}))["hidden"],
        "camera"
    );
    assert_eq!(
        ask(&mut s, &a, "screen.input", ev.clone())["error"],
        "screen_hidden"
    );
    assert_eq!(h.touches.borrow().len(), 2);
    h.hidden.set(None);
    // Revoked: the session ends with it.
    let a_id = {
        let me = s.check(&a, at(0)).unwrap().hash.clone();
        s.list(at(0))
            .iter()
            .find(|x| x.hash == me)
            .unwrap()
            .id()
            .to_string()
    };
    assert_eq!(
        ask(&mut s, &b, "sessions.revoke", json!({"id": a_id}))["ok"],
        true
    );
    assert!(!s.remote.active());
    assert_eq!(h.signs.borrow().last().unwrap(), &None);
    // Now the other may; Stop in the browser ends it.
    assert_eq!(ask(&mut s, &b, "screen.start", json!({}))["ok"], true);
    assert_eq!(ask(&mut s, &b, "screen.stop", json!({}))["ok"], true);
    assert!(!s.remote.active());
    // Stop on the screen: nobody for a while.
    assert_eq!(ask(&mut s, &b, "screen.start", json!({}))["ok"], true);
    remote_stop(&h, &mut s, End::Screen, at(0));
    assert_eq!(
        ask(&mut s, &b, "screen.start", json!({}))["error"],
        "screen_stopped"
    );
}

/// «Ask on the screen first»: a start only asks the room; nothing is sent nor touched until
/// Allow; Deny and silence are told to the browser.
#[test]
fn the_remote_screen_asks_the_room_first() {
    let h = host("remote-confirm");
    let mut s = Sessions::default();
    let a = pair(&h, &mut s);
    s.skip_pause();
    let b = pair(&h, &mut s);
    h.remote_on.set(true);
    h.remote_confirm.set(true);
    let ask = |s: &mut Sessions, t: &str, op: &str, extra: Value| {
        let mut r = json!({"op": op, "token": t, "peer": "192.0.2.24"});
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        call(&h, s, r)
    };
    // The screen cannot ask now (a conversation, a dialog...): refused, nothing kept.
    h.remote_can_ask.set(false);
    assert_eq!(
        ask(&mut s, &a, "screen.start", json!({}))["error"],
        "screen_cannot_ask"
    );
    assert!(!s.remote.active());
    h.remote_can_ask.set(true);
    let st = ask(&mut s, &a, "screen.start", json!({}));
    assert_eq!(
        (st["ok"].clone(), st["waiting"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(*h.remote_asks.borrow(), ["Chrome macOS"]);
    assert!(
        h.signs.borrow().is_empty(),
        "no sign, no capture before Allow"
    );
    // Waiting: no picture, no touch, no home; asking again does not ask twice.
    assert_eq!(ask(&mut s, &a, "screen.frame", json!({}))["waiting"], true);
    let ev = json!({"events": [{"k": "d", "x": 0.5, "y": 0.5}]});
    assert_eq!(
        ask(&mut s, &a, "screen.input", ev.clone())["error"],
        "screen_waiting"
    );
    assert_eq!(
        ask(&mut s, &a, "screen.home", json!({}))["error"],
        "screen_waiting"
    );
    assert!(h.touches.borrow().is_empty());
    assert_eq!(ask(&mut s, &a, "screen.start", json!({}))["waiting"], true);
    assert_eq!(h.remote_asks.borrow().len(), 1);
    assert_eq!(ask(&mut s, &a, "screen.status", json!({}))["waiting"], true);
    // Nobody else meanwhile.
    assert_eq!(
        ask(&mut s, &b, "screen.start", json!({}))["error"],
        "screen_busy"
    );
    // Allow: the sign, the frames, the touches.
    remote_answer(&h, &mut s, true, at(0));
    assert_eq!(
        h.signs.borrow().last().unwrap().as_deref(),
        Some("Chrome macOS")
    );
    assert_eq!(ask(&mut s, &a, "screen.frame", json!({}))["seq"], 3);
    assert_eq!(ask(&mut s, &a, "screen.input", ev.clone())["ok"], true);
    assert_eq!(ask(&mut s, &a, "screen.stop", json!({}))["ok"], true);
    // Cancel in the browser while the screen asks: the question goes, and it counts as
    // unanswered (a loop of start and stop cannot keep asking the room).
    ask(&mut s, &a, "screen.start", json!({}));
    assert!(s.remote.asking().is_some());
    let asks = h.remote_asks.borrow().len();
    assert_eq!(ask(&mut s, &a, "screen.stop", json!({}))["ok"], true);
    assert!(!s.remote.active());
    assert_eq!(h.signs.borrow().last().unwrap(), &None);
    assert_eq!(
        ask(&mut s, &a, "screen.start", json!({}))["error"],
        "screen_unanswered"
    );
    assert_eq!(h.remote_asks.borrow().len(), asks, "no new question");
    // Deny: the browser is told; that device stays out.
    ask(&mut s, &b, "screen.start", json!({}));
    remote_answer(&h, &mut s, false, at(0));
    assert!(!s.remote.active());
    assert_eq!(
        ask(&mut s, &b, "screen.frame", json!({}))["error"],
        "screen_denied"
    );
    assert_eq!(
        ask(&mut s, &b, "screen.start", json!({}))["error"],
        "screen_denied"
    );
    // An answer with nothing asked does nothing.
    remote_answer(&h, &mut s, true, at(0));
    assert!(!s.remote.active());
}

/// No access dialog while a browser controls the screen (it could answer it).
#[test]
fn no_access_dialog_during_a_remote_session() {
    let h = host("remote-ask");
    let mut s = Sessions::default();
    let a = pair(&h, &mut s);
    h.remote_on.set(true);
    let start = json!({"op": "screen.start", "token": a, "peer": "192.0.2.24"});
    assert_eq!(call(&h, &mut s, start)["ok"], true);
    s.skip_pause();
    let asked = h.asked.borrow().len();
    let r = call(
        &h,
        &mut s,
        json!({"op": "pair.request", "peer": "192.0.2.30"}),
    );
    assert_eq!(r["error"], "cannot_ask");
    assert_eq!(h.asked.borrow().len(), asked, "no dialog");
    call(&h, &mut s, json!({"op": "screen.stop", "token": a}));
    s.skip_pause();
    let r = call(
        &h,
        &mut s,
        json!({"op": "pair.request", "peer": "192.0.2.30"}),
    );
    assert_eq!(r["ok"], true);
}

/// The board from the browser: pages and widgets added, a tile placed, what the body never
/// keeps (a lock, a gate, a never-domain service) dropped with its reason, the preview as
/// the screen draws it, the home's turn following the custom widgets, undo once.
#[test]
fn the_board_from_the_browser() {
    let h = host("board");
    let mut s = Sessions::default();
    let t = pair(&h, &mut s);
    let mut ask = |op: &str, extra: Value| {
        let mut r = json!({"op": op, "token": t, "lang": ["en"]});
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        call(&h, &mut s, r)
    };
    let g = ask("board.get", json!({}));
    assert_eq!(g["canvases"], json!([]));
    assert_eq!(g["grids"]["page"], json!([6, 4]));
    let a = ask("board.page.add", json!({"name": "Living room"}));
    assert_eq!(a["added"], "p1");
    assert_eq!(a["canvases"][0]["label"], "Living room");
    // A tile of each: a shutter (asks first by default), a lock and a gate (never), a
    // light 3x1 (no size), an Advanced service of a never-domain.
    let tiles = json!([
        {"x": 0, "y": 0, "w": 1, "h": 1, "kind": "button", "entity_id": "cover.living_room"},
        {"x": 1, "y": 0, "w": 1, "h": 1, "kind": "button", "entity_id": "lock.front"},
        {"x": 2, "y": 0, "w": 1, "h": 1, "kind": "button", "entity_id": "cover.garage"},
        {"x": 0, "y": 1, "w": 3, "h": 1, "kind": "button", "entity_id": "light.lamp"},
        {"x": 0, "y": 2, "w": 2, "h": 1, "kind": "level", "entity_id": "light.lamp", "icon": "ceiling-light"},
        {"x": 3, "y": 3, "w": 1, "h": 1, "kind": "button", "entity_id": "scene.movie_night",
         "service": "lock.unlock", "service_data": {"entity_id": "lock.front"}},
    ]);
    let r = ask("board.set", json!({"canvas": {"id": "p1", "tiles": tiles}}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["undo"], true);
    let dropped = r["dropped"].as_array().unwrap();
    assert_eq!(dropped.len(), 4, "{dropped:?}");
    let kept = &r["canvases"][0]["tiles"];
    assert_eq!(kept.as_array().unwrap().len(), 2);
    assert_eq!(kept[0]["tile"]["entity_id"], "cover.living_room");
    assert_eq!(kept[0]["confirm_default"], true);
    assert_eq!(kept[0]["draw"]["confirm"], true);
    assert_eq!(
        kept[0]["allowed"],
        json!({"button": [[1, 1], [2, 1], [2, 2], [4, 1]],
                                              "level": [[2, 1], [4, 1]]})
    );
    assert_eq!(kept[1]["draw"]["icon"], "ceiling-light");
    assert!(kept[1]["draw"]["path"].as_str().unwrap().starts_with('M'));
    assert_eq!(kept[1]["draw"]["state"], "unavailable", "no state yet");
    // Out of a canvas's limits, an unknown canvas, a tile that is no tile: refused whole.
    let many: Vec<Value> = (0..25)
        .map(|i| {
            json!({"x": i % 6, "y": i / 6, "w": 1, "h": 1,
            "kind": "button", "entity_id": format!("light.l{i}")})
        })
        .collect();
    assert_eq!(
        ask("board.set", json!({"canvas": {"id": "p1", "tiles": many}}))["error"],
        "list_full"
    );
    assert_eq!(
        ask("board.set", json!({"canvas": {"id": "p9", "tiles": []}}))["error"],
        "invalid"
    );
    assert_eq!(
        ask(
            "board.set",
            json!({"canvas": {"id": "p1", "tiles": [{"x": 0}]}})
        )["error"],
        "invalid"
    );
    // Undo: as before the last change; once.
    let u = ask("board.undo", json!({}));
    assert_eq!(u["canvases"][0]["tiles"], json!([]));
    assert_eq!(ask("board.undo", json!({}))["error"], "invalid");
    // Pages: a second one, renamed, reordered, removed.
    assert_eq!(ask("board.page.add", json!({}))["added"], "p2");
    ask("board.page.name", json!({"canvas": "p2", "name": "Night"}));
    let o = ask("board.page.order", json!({"order": ["p2", "p1"]}));
    assert_eq!(o["canvases"][0]["name"], "Night");
    assert_eq!(
        ask("board.page.order", json!({"order": ["p2"]}))["error"],
        "invalid"
    );
    assert_eq!(
        ask(
            "board.page.name",
            json!({"canvas": "p2", "name": "x".repeat(60)})
        )["error"],
        "invalid"
    );
    let r = ask("board.page.remove", json!({"canvas": "p2"}));
    assert_eq!(r["canvases"].as_array().unwrap().len(), 1);
    assert_eq!(
        ask("board.widget.remove", json!({"canvas": "p1"}))["error"],
        "invalid"
    );
    // A custom widget: a page of the home's turn, on, named with it.
    let custom2 = crate::ui::widgets::Page::new(crate::ui::widgets::Kind::Custom, 2);
    let w = ask("board.widget.add", json!({"name": "Lights"}));
    assert_eq!(w["added"], "w1");
    let w = ask("board.widget.add", json!({}));
    assert_eq!(w["added"], "w2");
    assert_eq!(w["canvases"][2]["page"], "custom-2");
    assert_eq!(w["canvases"][2]["on"], true);
    assert!(h.widget_pages().contains(&(custom2, true)));
    ask(
        "board.widget.name",
        json!({"canvas": "w2", "name": "Climate"}),
    );
    assert!(
        h.model
            .settings
            .widget_names()
            .contains(&(custom2, "Climate".into()))
    );
    ask("board.widget.remove", json!({"canvas": "w2"}));
    assert!(!h.widget_pages().iter().any(|(p, _)| *p == custom2));
    // Undo brings it back, with its page.
    ask("board.undo", json!({}));
    assert!(h.widget_pages().contains(&(custom2, true)));
    for _ in 0..2 {
        ask("board.widget.add", json!({}));
    }
    assert_eq!(ask("board.widget.add", json!({}))["error"], "list_full");
    // The search offers what a tile may be, never a lock or a gate; typed words count.
    let all = ask("board.search", json!({"q": ""}));
    let ids: Vec<&str> = all["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["entity_id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&"light.lamp") && ids.contains(&"cover.living_room"),
        "{ids:?}"
    );
    for never in [
        "lock.front",
        "cover.garage",
        "switch.relay_2",
        "alarm_control_panel.house",
        "camera.garden",
    ] {
        assert!(!ids.contains(&never), "{never}");
    }
    let shutter = ask("board.search", json!({"q": "shutter"}));
    let hit = &shutter["hits"][0];
    assert_eq!(
        (
            hit["entity_id"].as_str(),
            hit["kind"].as_str(),
            hit["confirm"].as_bool()
        ),
        (Some("cover.living_room"), Some("button"), Some(true))
    );
    assert_eq!(hit["icon"], "window-shutter");
    assert_eq!(
        ask("board.search", json!({"q": "lamp"}))["error"],
        "search_wait"
    );
    assert_eq!(ask("board.search", json!({"q": "<x>"}))["error"], "invalid");
    // The icons: the built-in ones without the bundle's file.
    let i = ask("board.icons", json!({"q": "lightbulb"}));
    assert_eq!(i["all"], false);
    assert_eq!(i["icons"][0]["name"], "lightbulb");
    assert_eq!(
        ask("board.icons", json!({"q": "lamp"}))["error"],
        "search_wait"
    );
    assert_eq!(
        ask("board.icons", json!({"q": "<svg>"}))["error"],
        "invalid"
    );
}

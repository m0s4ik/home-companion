// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The widget's pages and what each one shows.

use super::*;

impl Settings {
    /// The `[widgets]` section as it is (empty without one).
    fn widgets_table(&self) -> toml::Table {
        self.table()
            .and_then(|t| t.get("widgets")?.as_table().cloned())
            .unwrap_or_default()
    }

    /// Changes some keys of `[widgets]`, keeping the others (the markets, the cities...).
    pub(crate) fn save_widgets_keys(&self, f: impl FnOnce(&mut toml::Table)) {
        let mut t = self.widgets_table();
        f(&mut t);
        self.save_logged("widgets", t.into());
    }

    /// The pages listed under `key` of `[widgets]` (unknown keys left out; None: no such key).
    fn widget_keys(t: &toml::Table, key: &str) -> Option<Vec<crate::ui::widgets::Page>> {
        use crate::ui::widgets::Page;
        Some(
            t.get(key)?
                .as_array()?
                .iter()
                .filter_map(|v| v.as_str().and_then(Page::from_key))
                .collect(),
        )
    }

    /// The kinds this file has seen (`seen`): their default never applies again. Without it,
    /// the first version's file: its three, or every kind if it turned every page off (the user
    /// turned the widget off: a new page must not turn it back on).
    fn widgets_seen(t: &toml::Table) -> Vec<crate::ui::widgets::Kind> {
        use crate::ui::widgets::Kind;
        Self::widget_keys(t, "seen")
            .map(|s| s.iter().map(|p| p.kind).collect())
            .unwrap_or_else(|| match Self::widget_keys(t, "on") {
                Some(on) if on.is_empty() => Kind::ALL.to_vec(),
                _ => Kind::FIRST.to_vec(),
            })
    }

    /// A page this file has not seen that turns on by itself (its kind's default, once).
    fn widget_new_on(p: crate::ui::widgets::Page, seen: &[crate::ui::widgets::Kind]) -> bool {
        p.n == 1 && !seen.contains(&p.kind) && p.kind.default_on()
    }

    /// Settings → Widgets: the order of every page in the turn (`[widgets] order`):
    /// the pages listed, unknown and repeated keys left out, then the first page of every
    /// other kind in the default order. Without it: the pages that are on in their order, then
    /// the rest. A page new to the file that turns on by itself ([`Self::widgets`]) takes its
    /// place right after the last page that is on (the first place if none is), so it is
    /// seen among them and not at the end of the list. The second page of a kind
    /// ("quotes-2") is there only when listed.
    pub fn widget_order(&self) -> Vec<crate::ui::widgets::Page> {
        use crate::ui::widgets::Page;
        let t = self.widgets_table();
        let listed = |key: &str| -> Vec<Page> {
            let mut out: Vec<Page> = Vec::new();
            for p in Self::widget_keys(&t, key).into_iter().flatten() {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
            out
        };
        let mut order = listed("order");
        if order.is_empty() {
            order = listed("on");
        }
        if order.is_empty() {
            return Page::all();
        }
        let seen = Self::widgets_seen(&t);
        // What is on as the file says (without `on`, every page on by default).
        let on = Self::widget_keys(&t, "on");
        let is_on = |p: &Page| match &on {
            Some(on) => on.contains(p),
            None => p.kind.default_on(),
        };
        let mut after = order.iter().rposition(is_on).map_or(0, |i| i + 1);
        for p in Page::all() {
            if order.contains(&p) {
                continue;
            }
            if Self::widget_new_on(p, &seen) {
                order.insert(after, p);
                after += 1;
            } else {
                order.push(p);
            }
        }
        order
    }

    pub fn save_widget_order(&self, order: &[crate::ui::widgets::Page]) {
        let keys: Vec<toml::Value> = order.iter().map(|k| k.key().into()).collect();
        self.save_widgets_keys(|t| {
            t.insert("order".into(), keys.into());
        });
    }

    /// Settings → Widgets: the pages of the home's widget that are on, in the turn's
    /// order, and its interval in seconds (0 = by hand only). `[widgets] on = ["next", ...]`,
    /// `every = 20`; without the section every page is on but who is home, every 20 s. A page
    /// this file has not seen yet (`seen`; without it: the first version's three) takes its
    /// default once. An interval that is not one of the choices is the default.
    pub fn widgets(&self) -> (Vec<crate::ui::widgets::Page>, u32) {
        use crate::ui::widgets::{DEFAULT_EVERY, EVERY_CHOICES, Page};
        let default_every = DEFAULT_EVERY.as_secs() as u32;
        let t = self.widgets_table();
        let order = self.widget_order();
        let seen = Self::widgets_seen(&t);
        let on: Vec<Page> = match Self::widget_keys(&t, "on") {
            Some(listed) => order
                .iter()
                .copied()
                .filter(|p| listed.contains(p) || Self::widget_new_on(*p, &seen))
                .collect(),
            None => order
                .iter()
                .copied()
                .filter(|p| p.kind.default_on())
                .collect(),
        };
        let every = t
            .get("every")
            .and_then(|v| v.as_integer())
            .and_then(|e| u32::try_from(e).ok())
            .filter(|e| EVERY_CHOICES.contains(e))
            .unwrap_or(default_every);
        (on, every)
    }

    /// The pages of `kind` in the turn (the first always).
    fn pages_of(&self, kind: crate::ui::widgets::Kind) -> Vec<crate::ui::widgets::Page> {
        self.widget_order()
            .into_iter()
            .filter(|p| p.kind == kind)
            .collect()
    }

    /// The names given to the pages (`[widgets] names = {"quotes-2" = "Crypto"}`), cleaned.
    pub fn widget_names(&self) -> Vec<(crate::ui::widgets::Page, String)> {
        use crate::ui::widgets::Page;
        let t = self.widgets_table();
        let order = self.widget_order();
        let mut out: Vec<(Page, String)> = Vec::new();
        for (k, v) in t
            .get("names")
            .and_then(|v| v.as_table())
            .into_iter()
            .flatten()
        {
            if let (Some(p), Some(name)) = (Page::from_key(k), v.as_str())
                && order.contains(&p)
            {
                let name = clean_page_name(name);
                if !name.is_empty() {
                    out.push((p, name));
                }
            }
        }
        out
    }

    /// A page's name ("" none: the kind's word).
    pub fn save_widget_name(&self, page: crate::ui::widgets::Page, name: &str) {
        let (key, name) = (page.key(), clean_page_name(name));
        self.save_widgets_keys(|t| {
            let names = t
                .entry("names")
                .or_insert_with(|| toml::Table::new().into());
            if let Some(n) = names.as_table_mut() {
                if name.is_empty() {
                    n.remove(&key);
                } else {
                    n.insert(key, name.into());
                }
            }
        });
    }

    /// Another page of a kind that repeats: on, in the turn after the last page that is on (at
    /// `at` in the whole order when given), with an empty list.
    pub fn add_widget_page(&self, page: crate::ui::widgets::Page, at: Option<usize>, on: bool) {
        let mut order = self.widget_order();
        let (mut list, every) = self.widgets();
        if order.contains(&page) {
            return;
        }
        let at = at.unwrap_or_else(|| {
            list.last()
                .and_then(|l| order.iter().position(|p| p == l))
                .map_or(0, |i| i + 1)
        });
        order.insert(at.min(order.len()), page);
        if on {
            list.push(page);
        }
        let list: Vec<_> = order.iter().copied().filter(|p| list.contains(p)).collect();
        self.save_widget_order(&order);
        self.save_widgets(&list, every);
        let key = page.key();
        self.save_widgets_keys(|t| {
            t.remove(&key);
        });
    }

    /// A second (third...) page gone, with its list and its name.
    pub fn remove_widget_page(&self, page: crate::ui::widgets::Page) {
        if page.n <= 1 {
            return;
        }
        let order: Vec<_> = self
            .widget_order()
            .into_iter()
            .filter(|p| *p != page)
            .collect();
        let (on, every) = self.widgets();
        let on: Vec<_> = on.into_iter().filter(|p| *p != page).collect();
        self.save_widget_order(&order);
        self.save_widgets(&on, every);
        let key = page.key();
        self.save_widgets_keys(|t| {
            t.remove(&key);
            if let Some(n) = t.get_mut("names").and_then(|v| v.as_table_mut()) {
                n.remove(&key);
            }
        });
    }

    /// The markets chosen from the browser, page by page (`[[widgets.quotes]]`,
    /// `[[widgets.quotes-2]]`...): malformed entries, invalid ids and repeats left out, names
    /// cleaned, at most [`crate::feeds::MAX_QUOTES`] a page.
    pub fn quotes(&self) -> crate::ui::widgets::Lists<crate::feeds::QuoteChoice> {
        use crate::feeds::{MAX_QUOTES, QuoteChoice, clean_name};
        self.page_lists(crate::ui::widgets::Kind::Quotes, MAX_QUOTES, |v| {
            let mut q = v.clone().try_into::<QuoteChoice>().ok()?;
            q.name = clean_name(&q.name);
            q.valid().then_some((q.key(), q))
        })
    }

    pub fn save_quotes(&self, n: u8, quotes: &[crate::feeds::QuoteChoice]) {
        self.save_list(crate::ui::widgets::Kind::Quotes, n, quotes);
    }

    /// The lists of a kind's pages: `parse` gives an item and its key (repeats left out).
    fn page_lists<T: Clone>(
        &self,
        kind: crate::ui::widgets::Kind,
        max: usize,
        parse: impl Fn(&toml::Value) -> Option<(String, T)>,
    ) -> crate::ui::widgets::Lists<T> {
        let t = self.widgets_table();
        let mut out = crate::ui::widgets::Lists::default();
        for p in self.pages_of(kind) {
            let mut keys: Vec<String> = Vec::new();
            let mut list: Vec<T> = Vec::new();
            for v in t
                .get(&p.key())
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                if let Some((k, x)) = parse(v)
                    && !keys.contains(&k)
                {
                    keys.push(k);
                    list.push(x);
                }
            }
            list.truncate(max);
            out.set(p.n, list);
        }
        out
    }

    fn save_list<T: serde::Serialize>(&self, kind: crate::ui::widgets::Kind, n: u8, items: &[T]) {
        let list: Vec<toml::Value> = items
            .iter()
            .filter_map(|q| toml::Value::try_from(q).ok())
            .collect();
        let key = crate::ui::widgets::Page::new(kind, n).key();
        self.save_widgets_keys(|t| {
            t.insert(key, list.into());
        });
    }

    /// The other cities chosen from the browser, page by page (`[[widgets.cities]]`...): as the
    /// markets, at most [`crate::feeds::MAX_CITIES`] a page, coordinates checked.
    pub fn cities(&self) -> crate::ui::widgets::Lists<crate::feeds::CityChoice> {
        use crate::feeds::{CityChoice, MAX_CITIES, clean_name};
        self.page_lists(crate::ui::widgets::Kind::Cities, MAX_CITIES, |v| {
            let mut c = v.clone().try_into::<CityChoice>().ok()?;
            c.name = clean_name(&c.name);
            c.region = clean_name(&c.region);
            c.country = clean_name(&c.country);
            (c.valid() && !c.name.is_empty()).then_some((c.key(), c))
        })
    }

    pub fn save_cities(&self, n: u8, cities: &[crate::feeds::CityChoice]) {
        self.save_list(crate::ui::widgets::Kind::Cities, n, cities);
    }

    /// Home Assistant's sensors, page by page (`[widgets] sensors = [...]`, `sensors-2`...).
    pub fn sensors(&self) -> crate::ui::widgets::Lists<String> {
        self.page_lists(
            crate::ui::widgets::Kind::Sensors,
            crate::ha::widgets::MAX_SENSORS,
            |v| {
                let id = v
                    .as_str()
                    .filter(|id| valid_entity(id, &["sensor", "input_number"]))?;
                Some((id.to_string(), id.to_string()))
            },
        )
    }

    pub fn save_sensors(&self, n: u8, ids: &[String]) {
        self.save_list(crate::ui::widgets::Kind::Sensors, n, ids);
    }

    /// Home Assistant's entities for the widget (every sensors' page's, `player`, `people`, the
    /// checks): what the hub subscribes to (ha/widgets.rs). Ids are checked for their domain.
    pub fn widget_ha(&self) -> crate::ha::widgets::Want {
        use crate::ha::widgets::MAX_PEOPLE;
        let t = self.widgets_table();
        let ids = |key: &str, domains: &[&str], max: usize| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for v in t.get(key).and_then(|v| v.as_array()).into_iter().flatten() {
                if let Some(id) = v.as_str().filter(|id| valid_entity(id, domains))
                    && !out.iter().any(|o| o == id)
                {
                    out.push(id.to_string());
                }
            }
            out.truncate(max);
            out
        };
        let flag = |k: &str| t.get(k).and_then(|v| v.as_bool()).unwrap_or(true);
        crate::ha::widgets::Want {
            sensors: self.sensors().union(|s| s.clone()),
            player: t
                .get("player")
                .and_then(|v| v.as_str())
                .filter(|id| valid_entity(id, &["media_player"]))
                .unwrap_or("")
                .to_string(),
            people: Some(ids("people", &["person"], MAX_PEOPLE)),
            openings: flag("check_openings"),
            batteries: flag("check_batteries"),
            ..Default::default()
        }
    }

    /// The player, the people and the checks (the sensors are saved page by page:
    /// [`Settings::save_sensors`]).
    pub fn save_widget_ha(&self, w: &crate::ha::widgets::Want) {
        let w = w.clone();
        self.save_widgets_keys(move |t| {
            let list = |v: &[String]| -> toml::Value {
                v.iter()
                    .map(|s| toml::Value::from(s.as_str()))
                    .collect::<Vec<_>>()
                    .into()
            };
            t.insert("player".into(), w.player.as_str().into());
            t.insert("people".into(), list(w.people.as_deref().unwrap_or(&[])));
            t.insert("check_openings".into(), w.openings.into());
            t.insert("check_batteries".into(), w.batteries.into());
        });
    }

    /// The currency of the coins (`[widgets] currency`): "usd" unless one of the choices.
    pub fn widget_currency(&self) -> String {
        self.widgets_table()
            .get("currency")
            .and_then(|v| v.as_str())
            .filter(|c| crate::feeds::coingecko::valid_currency(c))
            .unwrap_or("usd")
            .to_string()
    }

    pub fn save_widget_currency(&self, currency: &str) {
        let c = currency.to_string();
        self.save_widgets_keys(|t| {
            t.insert("currency".into(), c.into());
        });
    }

    /// The pages on and the interval; every page is then `seen` (its default never applies
    /// again).
    pub fn save_widgets(&self, on: &[crate::ui::widgets::Page], every: u32) {
        use crate::ui::widgets::Kind;
        let keys: Vec<toml::Value> = on.iter().map(|k| k.key().into()).collect();
        let seen: Vec<toml::Value> = Kind::ALL.iter().map(|k| k.key().into()).collect();
        // The whole order is written with `seen`: the places of the pages turned off are kept,
        // and a new page's place (widget_order) sticks once its default no longer applies.
        let order: Vec<toml::Value> = self.widget_order().iter().map(|k| k.key().into()).collect();
        self.save_widgets_keys(|t| {
            t.insert("order".into(), order.into());
            t.insert("on".into(), keys.into());
            t.insert("every".into(), (every as i64).into());
            t.insert("seen".into(), seen.into());
        });
    }
}

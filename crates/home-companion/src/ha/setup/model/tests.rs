// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The model's choice against the forms of Home Assistant's integrations, each as its own config
//! flow behaves (read in their sources, 2026.6 to 2026.12). The names of the models are invented.

use super::*;

/// How an integration shows the model.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    /// 2026.12: in the first form, hidden while "recommended" is on, then a page with the
    /// model's own settings. `true`: with a list, else free text (OpenAI).
    Together(bool),
    /// OpenAI before: page 1 (prompt, tools, "recommended"), page 2 (the model as text, the limits),
    /// page 3 (the model's settings).
    Pages,
    /// Google before: the first form again, with the model, when "recommended" changes.
    Again,
    /// Ollama: always there, no "recommended"; a model not downloaded is downloaded first.
    Plain,
    /// "Recommended" and nothing else: whatever is sent is saved.
    Bare,
}

struct Ha {
    shape: Shape,
    admin: bool,
    /// The agents' data, by subentry: "ours" and "other".
    data: Map<String, Value>,
    /// The open flow: its agent, its page, what was sent so far.
    flow: Option<(String, u8, Map<String, Value>)>,
    /// Models the AI's list has.
    list: Vec<(&'static str, &'static str)>,
    /// The last page refuses.
    refuse: bool,
    /// Home Assistant stops answering at this page.
    broken: Option<u8>,
    saves: u32,
    /// Flows closed, and those closed that were over already (404).
    closed: u32,
    late: u32,
    /// The MCP servers that are not loaded: the form neither offers nor shows their tools.
    away: Vec<&'static str>,
    /// The ones switched off by the user.
    disabled: Vec<&'static str>,
    /// The one that goes away once the agent is saved.
    leaves: Option<&'static str>,
}

const PROMPT: &str = "You are Alfred.";

impl Ha {
    fn new(shape: Shape, ours: Value) -> Ha {
        let mut ours = ours;
        ours["prompt"] = json!(PROMPT);
        ours["llm_hass_api"] = json!(["mcp-one", "mcp-two"]);
        let mut data = Map::new();
        data.insert("ours".into(), ours);
        data.insert(
            "other".into(),
            json!({"prompt": "Other", "chat_model": "m-old"}),
        );
        Ha {
            shape,
            admin: true,
            data,
            flow: None,
            list: vec![("m-old", "Old"), ("m-new", "New"), ("m-best", "Best")],
            refuse: false,
            broken: None,
            saves: 0,
            closed: 0,
            late: 0,
            away: Vec::new(),
            disabled: Vec::new(),
            leaves: None,
        }
    }

    fn page(&self, page: u8, d: &Map<String, Value>) -> Value {
        let field = |n: &str, more: Value| {
            let mut f = more;
            f["name"] = json!(n);
            // Google shows a null where nothing was ever set.
            let empty = matches!(self.shape, Shape::Again).then_some(&Value::Null);
            if let Some(v) = d.get(n).or(empty) {
                f["description"] = json!({"suggested_value": v});
            }
            f
        };
        let options: Vec<Value> = (self.list.iter())
            .map(|(v, l)| json!({"value": v, "label": l}))
            .collect();
        let list = json!({"select": {"options": options, "mode": "dropdown"}});
        let off = json!({"field": "recommended", "value": false});
        let on = d.get("recommended") == Some(&json!(true));
        // As the integrations do: only what is loaded is offered, and shown as in use.
        let there = |id: &str| !self.away.contains(&id) && !self.disabled.contains(&id);
        let apis: Vec<Value> = [("mcp-one", "One"), ("mcp-two", "Two")]
            .iter()
            .filter(|(id, _)| there(id))
            .map(|(id, name)| json!({"value": id, "label": name}))
            .collect();
        let mut tools = field(
            "llm_hass_api",
            json!({"selector": {"select": {"multiple": true, "options": apis}}}),
        );
        if let Some(Value::Array(shown)) = tools.pointer_mut("/description/suggested_value") {
            shown.retain(|v| there(v.as_str().unwrap()));
        }
        let first = vec![
            field("prompt", json!({"selector": {"template": {}}})),
            tools,
        ];
        // The switch has a default, not a suggested value.
        let switch = json!({"name": "recommended", "type": "boolean", "required": true,
            "default": on});
        let limits = field("max_tokens", json!({"type": "integer", "default": 3000}));
        match (self.shape, page) {
            (Shape::Together(listed), 1) => {
                let mut model = field("chat_model", json!({"default": "m-best", "visible": off}));
                if listed {
                    model["selector"] = list;
                } else {
                    model["type"] = json!("string");
                }
                let mut limits = limits;
                limits["visible"] = off;
                Value::Array([first, vec![switch, model, limits]].concat())
            }
            (Shape::Pages, 2) => json!([
                field("chat_model", json!({"type": "string", "default": "m-best"})),
                limits
            ]),
            // The model's own settings: "high" is not for all of them.
            (Shape::Together(_) | Shape::Pages, 3) => {
                let efforts = match d["chat_model"].as_str() {
                    Some("m-new" | "m-best") => json!(["low", "medium"]),
                    _ => json!(["low", "medium", "high"]),
                };
                json!([
                    field(
                        "effort",
                        json!({"default": "low", "selector": {"select": {"options": efforts}}})
                    ),
                    field("web_search", json!({"type": "boolean", "default": false}))
                ])
            }
            (Shape::Again, _) if !on => {
                let model = field("chat_model", json!({"default": "m-best", "selector": list}));
                Value::Array([first, vec![switch, model, limits]].concat())
            }
            (Shape::Plain, _) => {
                let mut list = list;
                list["select"]["custom_value"] = json!(true);
                let model = field("model", json!({"required": true, "selector": list}));
                Value::Array(
                    [
                        vec![model],
                        first,
                        vec![field("num_ctx", json!({"selector": {"number": {}}}))],
                    ]
                    .concat(),
                )
            }
            _ => Value::Array([first, vec![switch]].concat()),
        }
    }

    fn show(&mut self, sub: String, page: u8, d: Map<String, Value>, errors: Value) -> Value {
        let schema = self.page(page, &d);
        self.flow = Some((sub, page, d));
        json!({"type": "form", "flow_id": "f1", "data_schema": schema, "errors": errors})
    }

    fn save(&mut self, sub: String, d: Map<String, Value>) -> Value {
        self.saves += 1;
        self.data.insert(sub, Value::Object(d));
        self.away.extend(self.leaves.take());
        json!({"type": "abort", "flow_id": "f1", "reason": "reconfigure_successful"})
    }

    fn sent(&mut self, body: Map<String, Value>) -> Result<Value, String> {
        let (sub, page, before) = self.flow.take().ok_or("HTTP 404 Invalid flow")?;
        if self.broken == Some(page) {
            self.flow = Some((sub, page, before));
            return Err("timed out".into());
        }
        // The schema: options, and no null.
        for x in self.page(page, &before).as_array().unwrap() {
            let v = body.get(x["name"].as_str().unwrap());
            if v.is_some_and(|v| v.is_null() || !takes(x, v)) {
                self.flow = Some((sub, page, before));
                return Err(format!("HTTP 400 not valid: {}", x["name"]));
            }
        }
        let on = body.get("recommended") == Some(&json!(true));
        let was_on = before.get("recommended") == Some(&json!(true));
        let mut d = before.clone();
        d.extend(body.clone());
        Ok(match (self.shape, page) {
            (Shape::Together(_) | Shape::Pages, 1) if on => {
                let mut d = body;
                // What the switch hides is not kept.
                d.retain(|k, _| !matches!(k.as_str(), "chat_model" | "max_tokens"));
                self.save(sub, d)
            }
            (Shape::Pages, 1) => self.show(sub, 2, d, json!({})),
            (Shape::Together(_), 1) | (Shape::Pages, 2) if d["chat_model"] == "m-bad" => {
                self.show(sub, page, d, json!({"chat_model": "model_not_supported"}))
            }
            (Shape::Together(_), 1) | (Shape::Pages, 2) => {
                // As the integrations do: a setting that is not for the new model goes.
                if d["chat_model"] != "m-old" && d.get("effort") == Some(&json!("high")) {
                    d.remove("effort");
                }
                self.show(sub, 3, d, json!({}))
            }
            (_, 3) if self.refuse => self.show(sub, 3, d, json!({"effort": "not_compatible"})),
            (Shape::Again, _) if on != was_on => self.show(sub, 1, body, json!({})),
            (Shape::Plain, _) if body["model"] == "m-far" => {
                self.flow = Some((sub, page, before));
                json!({"type": "progress", "flow_id": "f1", "progress_action": "download"})
            }
            (Shape::Again | Shape::Plain | Shape::Bare, _) => self.save(sub, body),
            _ => self.save(sub, d),
        })
    }

    fn ours(&self) -> &Value {
        &self.data["ours"]
    }

    fn read(&mut self, ask: bool) -> Option<Model> {
        read(self, "ai", "ours", ask).unwrap().1
    }

    fn change(&mut self, pick: &str) -> Result<(), Refused> {
        change(self, "ai", "ours", pick)
    }

    /// Nothing open, and nobody else's agent touched.
    fn tidy(&self) {
        assert!(self.flow.is_none(), "a flow left open: {:?}", self.flow);
        assert_eq!(
            self.data["other"],
            json!({"prompt": "Other", "chat_model": "m-old"})
        );
        assert_eq!(self.ours()["prompt"], PROMPT);
        assert_eq!(self.ours()["llm_hass_api"], json!(["mcp-one", "mcp-two"]));
    }
}

impl Api for Ha {
    fn ws(&mut self, msg: Value) -> Result<Value, String> {
        assert_eq!(msg["type"], "auth/current_user");
        Ok(json!({"is_admin": self.admin}))
    }

    fn rest(
        &mut self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        if path == "/api/config/config_entries/entry" {
            let entry = |id: &str, title: &str| {
                let api = format!("mcp-{id}");
                let off = self.disabled.contains(&api.as_str());
                let loaded = !off && !self.away.contains(&api.as_str());
                json!({"entry_id": id, "domain": "mcp", "title": title,
                    "disabled_by": off.then_some("user"),
                    "state": if loaded { "loaded" } else { "setup_retry" }})
            };
            let ai = json!({"entry_id": "ai", "domain": "ai", "title": "AI", "state": "loaded"});
            return Ok((200, json!([ai, entry("one", "One"), entry("two", "Two")])));
        }
        let at = path
            .strip_prefix("/api/config/config_entries/subentries/flow")
            .unwrap();
        let body = body.unwrap_or_default();
        Ok((
            200,
            match (method, at) {
                ("POST", "") => {
                    assert_eq!(body["source"], "reconfigure");
                    let sub = body["subentry_id"].as_str().unwrap().to_string();
                    let d = self.data.get(&sub).ok_or("HTTP 404")?;
                    let d = d.as_object().unwrap().clone();
                    self.show(sub, 1, d, Value::Null)
                }
                ("POST", "/f1") => self.sent(body.as_object().unwrap().clone())?,
                ("DELETE", "/f1") => {
                    if self.flow.take().is_none() {
                        self.late += 1;
                        return Err("HTTP 404 Invalid flow".into());
                    }
                    self.closed += 1;
                    Value::Null
                }
                _ => return Err(format!("{method} {path}")),
            },
        ))
    }
}

fn names(m: &Model) -> Vec<(String, String, bool)> {
    let lines = m.lines().into_iter();
    lines.map(|l| (l.id, l.name, l.on)).collect()
}

fn line(id: &str, name: &str, on: bool) -> (String, String, bool) {
    (id.into(), name.into(), on)
}

#[test]
fn a_list_in_the_first_form() {
    let mut ha = Ha::new(
        Shape::Together(true),
        json!({"recommended": false, "chat_model": "m-old", "max_tokens": 900,
            "effort": "high", "web_search": true}),
    );
    let m = ha.read(false).unwrap();
    assert_eq!(
        names(&m),
        [
            line(RECOMMENDED, "Best", false),
            line("m-old", "Old", true),
            line("m-new", "New", false),
        ]
    );
    assert_eq!((m.name().as_str(), m.unread), ("Old", false));
    ha.tidy();
    assert_eq!((ha.saves, ha.closed), (0, 1), "only read");

    // Another one: the limits and the search as they were, the effort it has not is its default.
    ha.change("m-new").unwrap();
    let d = ha.ours();
    assert_eq!(d["chat_model"], "m-new");
    assert_eq!(
        (&d["max_tokens"], &d["web_search"]),
        (&json!(900), &json!(true))
    );
    assert_eq!(
        (&d["effort"], &d["recommended"]),
        (&json!("low"), &json!(false))
    );
    ha.tidy();
    assert_eq!(ha.read(false).unwrap().now, "m-new");

    // The recommended one: its name in place of the other, the switch still off.
    ha.change(RECOMMENDED).unwrap();
    let d = ha.ours();
    assert_eq!(
        (&d["chat_model"], &d["recommended"]),
        (&json!("m-best"), &json!(false))
    );
    assert_eq!(
        (&d["max_tokens"], &d["web_search"]),
        (&json!(900), &json!(true))
    );
    ha.tidy();
    let m = ha.read(false).unwrap();
    assert_eq!(names(&m)[0], line(RECOMMENDED, "Best", true));

    // The same again: nothing written.
    let saves = ha.saves;
    ha.change(RECOMMENDED).unwrap();
    assert_eq!(ha.saves, saves);
    ha.tidy();
}

#[test]
fn a_list_hidden_by_the_switch_in_the_same_form() {
    let mut ha = Ha::new(Shape::Together(true), json!({"recommended": true}));
    let m = ha.read(false).unwrap();
    assert_eq!((m.now.as_str(), m.unread), ("m-best", false));
    assert_eq!(m.lines().len(), 3);
    ha.change("m-old").unwrap();
    let d = ha.ours();
    assert_eq!(
        (&d["chat_model"], &d["recommended"]),
        (&json!("m-old"), &json!(false))
    );
    ha.tidy();
}

#[test]
fn a_model_as_free_text() {
    let ours = || {
        json!({"recommended": false, "chat_model": "m-old", "max_tokens": 900,
            "effort": "medium", "web_search": true})
    };
    // OpenAI's form of 2026.12, and the three pages it had before.
    for shape in [Shape::Together(false), Shape::Pages] {
        let mut ha = Ha::new(shape, ours());
        let m = ha.read(false).unwrap();
        assert!(m.offered.is_empty() && !m.unread, "{shape:?}");
        let both = [
            line(RECOMMENDED, "m-best", false),
            line("m-old", "m-old", true),
        ];
        assert_eq!(names(&m), both, "{shape:?}");
        assert_eq!(ha.saves, 0);
        ha.tidy();

        // What the owner of a weak model needs: one touch.
        ha.change(RECOMMENDED).unwrap();
        let mut want = ha.data["ours"].clone();
        for (k, v) in ours().as_object().unwrap() {
            want[k] = v.clone();
        }
        want["chat_model"] = json!("m-best");
        assert_eq!(ha.ours(), &want, "{shape:?}: all the rest as it was");
        ha.tidy();
        assert_eq!(
            names(&ha.read(false).unwrap()),
            [line(RECOMMENDED, "m-best", true)]
        );

        // A model the form does not offer is not written.
        assert_eq!(ha.change("m-new").unwrap_err().key, "ha_failed_model_gone");
        assert_eq!(ha.ours(), &want);
        ha.tidy();
    }
}

#[test]
fn a_list_that_comes_when_the_switch_goes_off() {
    let mut ha = Ha::new(Shape::Again, json!({"recommended": true}));
    let before = ha.ours().clone();
    // A check does not touch the switch, not even in the flow.
    let m = ha.read(false).unwrap();
    assert!(m.unread);
    assert_eq!(names(&m), [line(RECOMMENDED, "", true)]);
    // The choice opened on the screen does.
    let m = ha.read(true).unwrap();
    assert_eq!((m.now.as_str(), m.unread), ("m-best", false));
    assert_eq!(m.lines().len(), 3);
    assert_eq!((ha.saves, ha.ours()), (0, &before), "only read");
    ha.tidy();

    ha.change("m-new").unwrap();
    let d = ha.ours();
    assert_eq!(
        (&d["chat_model"], &d["recommended"]),
        (&json!("m-new"), &json!(false))
    );
    ha.tidy();
    // From now on the form has it.
    let m = ha.read(false).unwrap();
    assert_eq!((m.now.as_str(), m.unread), ("m-new", false));
}

#[test]
fn a_form_without_the_switch() {
    let mut ha = Ha::new(Shape::Plain, json!({"model": "m-old", "num_ctx": 8192}));
    ha.list.push(("m-far", "Far"));
    let m = ha.read(false).unwrap();
    assert_eq!(m.recommended, None);
    assert_eq!(names(&m)[0], line("m-old", "Old", true));
    ha.change("m-new").unwrap();
    let d = ha.ours().clone();
    assert_eq!(
        (&d["model"], &d["num_ctx"]),
        (&json!("m-new"), &json!(8192))
    );
    ha.tidy();
    // To be downloaded first: not from here, and the flow (its download) is stopped.
    assert_eq!(
        ha.change("m-far").unwrap_err().key,
        "ha_failed_model_download"
    );
    assert_eq!(ha.ours(), &d);
    ha.tidy();
}

#[test]
fn a_form_that_says_nothing_of_the_model() {
    let mut ha = Ha::new(Shape::Bare, json!({"recommended": true}));
    // Not the other tests' agent: the form is remembered.
    let ours = ha.data["ours"].clone();
    ha.data.insert("bare".into(), ours.clone());
    let mut look = |ask| {
        let m = read(&mut ha, "ai", "bare", ask).unwrap().1.unwrap();
        (m, ha.data["bare"].clone(), ha.saves, ha.flow.is_none())
    };
    assert!(look(false).0.unread);
    // It was saved instead of going on: put back, and never tried again.
    let (m, now, saves, closed) = look(true);
    assert_eq!(names(&m), [line(RECOMMENDED, "", true)]);
    assert!(!m.unread && closed);
    assert_eq!((now, saves), (ours, 2));
    assert_eq!(look(true).2, 2);
    assert!(!look(false).0.unread);
    // No switch and no model: nothing to show.
    let mut ha = Ha::new(Shape::Bare, json!({}));
    let first = json!({"flow_id": "f1", "data_schema": [{"name": "prompt"}]});
    ha.flow = Some(("ours".into(), 1, Map::new()));
    let place = find(&mut ha, "ai", "ours", first, true);
    assert!(matches!(place, Ok(Place::Nowhere)));
    ha.tidy();
}

#[test]
fn what_is_refused_changes_nothing() {
    let ours = json!({"recommended": false, "chat_model": "m-old", "effort": "low"});
    let agent = || {
        let mut ha = Ha::new(Shape::Together(true), ours.clone());
        ha.list.push(("m-bad", "Bad"));
        ha
    };
    // The model itself; the page after it; Home Assistant gone half way.
    let mut ha = agent();
    let before = ha.ours().clone();
    let e = ha.change("m-bad").unwrap_err();
    assert_eq!(
        (e.key, e.why.as_str()),
        ("ha_failed_model", "model_not_supported")
    );
    assert_eq!((ha.ours(), ha.closed), (&before, 1));
    ha.tidy();

    let mut ha = agent();
    ha.refuse = true;
    let e = ha.change("m-new").unwrap_err();
    assert_eq!(
        (e.key, e.why.as_str()),
        ("ha_failed_model", "not_compatible")
    );
    assert_eq!(ha.ours(), &before);
    ha.tidy();

    for page in [1, 3] {
        let mut ha = agent();
        ha.broken = Some(page);
        assert_eq!(ha.change("m-new").unwrap_err().why, "timed out");
        assert_eq!((ha.ours(), ha.saves), (&before, 0));
        ha.tidy();
    }

    // Not an administrator: said, and nothing opened.
    let mut ha = agent();
    ha.admin = false;
    assert_eq!(ha.change("m-new").unwrap_err().key, "ha_failed_admin");
    assert_eq!((ha.ours(), ha.closed), (&before, 0));
    ha.tidy();
    // The agent deleted in Home Assistant.
    assert!(read(&mut ha, "ai", "gone", false).is_err());
}

/// A form does not show the tools of a server that is not loaded, and what it does not show would
/// be lost: the model waits.
#[test]
fn the_tools_of_a_server_that_is_away_are_not_lost() {
    let ours = json!({"recommended": false, "chat_model": "m-old", "model": "m-old"});
    for shape in [
        Shape::Together(true),
        Shape::Pages,
        Shape::Again,
        Shape::Plain,
    ] {
        for away in ["mcp-one", "mcp-two"] {
            let mut ha = Ha::new(shape, ours.clone());
            ha.away = vec![away];
            let before = ha.ours().clone();
            let pick = if shape == Shape::Pages {
                RECOMMENDED
            } else {
                "m-new"
            };
            let e = ha.change(pick).unwrap_err();
            let name = if away == "mcp-one" { "One" } else { "Two" };
            assert_eq!(
                (e.key, e.why.as_str()),
                ("ha_failed_model_tools", name),
                "{shape:?}"
            );
            assert_eq!((ha.ours(), ha.saves), (&before, 0), "{shape:?}");
            ha.tidy();
            // Back: the model changes, and the tools are still there.
            ha.away.clear();
            ha.change(pick).unwrap();
            assert_eq!(ha.saves, 1);
            ha.tidy();
        }
    }
    // One the user switched off is not waited for.
    let mut ha = Ha::new(Shape::Together(true), ours);
    ha.data["ours"]["llm_hass_api"] = json!(["mcp-one"]);
    ha.disabled = vec!["mcp-two"];
    ha.change("m-new").unwrap();
    assert_eq!(ha.ours()["llm_hass_api"], json!(["mcp-one"]));
}

/// Looking for the model may save the form too, where there is nothing behind "recommended".
#[test]
fn looking_for_the_model_does_not_lose_the_tools_either() {
    for (sub, on) in [("bare-on", true), ("bare-off", false)] {
        let mut ha = Ha::new(Shape::Bare, json!({"recommended": on}));
        let ours = ha.data["ours"].clone();
        // Not the other tests' agent: the form is remembered.
        ha.data.insert(sub.into(), ours.clone());
        ha.away = vec!["mcp-two"];
        let (_, m) = read(&mut ha, "ai", sub, true).unwrap();
        assert_eq!((&ha.data[sub], ha.saves), (&ours, 0));
        assert_eq!(m.map(|m| m.unread), on.then_some(true), "still to be read");
        ha.tidy();
        // Gone only after the first save: putting "recommended" back does not write without it.
        ha.away.clear();
        ha.leaves = Some("mcp-two");
        read(&mut ha, "ai", sub, true).unwrap();
        assert_eq!(ha.data[sub]["llm_hass_api"], json!(["mcp-one", "mcp-two"]));
    }
}

/// The list asked for did not come: it is not said that there is none.
#[test]
fn a_list_that_could_not_be_read() {
    let mut ha = Ha::new(Shape::Again, json!({"recommended": true}));
    ha.broken = Some(1);
    assert!(ha.read(true).unwrap().unread);
    ha.tidy();
}

#[test]
fn a_flow_that_is_over_is_not_closed() {
    let mut ha = Ha::new(
        Shape::Together(true),
        json!({"recommended": false, "chat_model": "m-old"}),
    );
    ha.change("m-new").unwrap();
    assert_eq!((ha.closed, ha.late), (0, 0));
}

#[test]
fn a_long_list_is_cut() {
    let options: Vec<Value> = (0..LISTED + 5).map(|i| json!(format!("m{i}"))).collect();
    let form = json!({"data_schema": [{"name": "model", "selector": {"select":
        {"options": options}}, "description": {"suggested_value": "m103"}}]});
    let m = model_of(&form, None).unwrap();
    assert!(m.more);
    assert_eq!(m.offered.len(), LISTED);
    assert_eq!(
        names(&m)[0],
        line("m103", "m103", true),
        "the one in use is there"
    );
}

#[test]
fn options_and_limits_of_a_field() {
    let old = json!({"type": "select", "options": [["a", "A"], ["b", "B"]]});
    assert_eq!(options(&old)[1].name, "B");
    assert!(takes(&old, &json!("a")) && !takes(&old, &json!("c")));
    let free = json!({"selector": {"select": {"options": ["a"], "custom_value": true}}});
    assert!(takes(&free, &json!("c")));
    let many = json!({"selector": {"select": {"options": ["a", "b"], "multiple": true}}});
    assert!(takes(&many, &json!(["a", "b"])) && !takes(&many, &json!(["a", "c"])));
    let number = json!({"selector": {"number": {"min": 1, "max": 5}}});
    assert!(takes(&number, &json!(5)) && !takes(&number, &json!(6)));
    let form = json!({"data_schema": [
        {"name": "n", "default": 2, "description": {"suggested_value": 9},
         "selector": {"number": {"min": 1, "max": 5}}},
        {"name": "gone", "description": {"suggested_value": "x"},
         "selector": {"select": {"options": ["a"]}}},
        {"name": "null", "description": {"suggested_value": null}}]});
    assert_eq!(Value::Object(kept(&form)), json!({"n": 2}));
}

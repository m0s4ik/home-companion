// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A Home Assistant in memory: what the setup asks it, and what it would answer.

use super::*;

/// A small Home Assistant in memory: config entries, subentries, flows, the entity registry,
/// states and pipelines, enough for the setup's calls.
#[derive(Default)]
pub(super) struct FakeHa {
    pub(super) admin: bool,
    pub(super) entries: Vec<Value>,
    pub(super) subs: HashMap<String, Vec<Value>>,
    pub(super) registry: Vec<Value>,
    pub(super) states: Vec<Value>,
    pub(super) pipelines: Vec<Value>,
    pub(super) preferred: String,
    pub(super) flows: HashMap<String, (String, Option<String>)>,
    pub(super) next: u32,
    pub(super) reloads: Vec<String>,
    /// States deleted (`DELETE /api/states/…`).
    pub(super) deleted_states: Vec<String>,
    pub(super) writes: u32,
    /// How often the whole entity registry was read.
    pub(super) lists: u32,
    /// The name of the body whose entries are being made (None: "Alfred").
    pub(super) title: Option<&'static str>,
    pub(super) areas: Vec<Value>,
    /// The satellite's area, by Wyoming entry.
    pub(super) in_area: HashMap<String, String>,
    pub(super) ai_task_pref: Option<String>,
    /// The timbres of a voice engine (`tts/engine/voices`).
    pub(super) voices: HashMap<String, Vec<&'static str>>,
    /// Where an AI keeps its web search switch: "first" (the first form), "model" (the
    /// model settings, shown when not recommended), "refuse" (first form, refused with
    /// tools attached); none = no switch.
    pub(super) search: HashMap<String, &'static str>,
    /// A flow on its second form: the first form's data.
    pub(super) steps: HashMap<String, Value>,
    /// The data of voice and transcription subentries ("tts"/"stt"), by subentry, and
    /// their open reconfigure flows.
    pub(super) speech: HashMap<String, Value>,
    pub(super) speech_flows: HashMap<String, String>,
    /// Where each Wyoming ("host:port") and MCP (url) entry points.
    pub(super) points: HashMap<String, String>,
    /// Another body with the same name, alive at this address.
    pub(super) other_body: Option<&'static str>,
    /// The body cannot be reached (a firewall, its network).
    pub(super) body_down: bool,
    /// The Wyoming integration can be reconfigured (Home Assistant 2027).
    pub(super) reconfigure: bool,
    pub(super) reconfigure_flows: HashMap<String, String>,
    /// A failed setup says which address it tried.
    pub(super) says_why: bool,
    /// The body's tools are read by something else during each of the next reloads, whatever
    /// they reload (Home Assistant's own reading, a tool it calls).
    pub(super) readings: u32,
    /// Home Assistant tells what an MCP server said of itself (2026.11): the servers' names
    /// and one of their tools, by url. None: it does not.
    pub(super) servers: Option<HashMap<&'static str, (&'static str, &'static str)>>,
    /// An AI that lost an agent loads again, and its others' settings cannot be opened meanwhile.
    pub(super) loads_slowly: bool,
    /// The AIs that are loading again.
    pub(super) loading: Vec<String>,
    /// An agent's settings are refused when they are sent.
    pub(super) refuses: bool,
}

impl FakeHa {
    pub(super) fn reachable(&self, at: &str) -> bool {
        (!self.body_down && at.contains("192.0.2.7:"))
            || self.other_body.is_some_and(|h| at.contains(h))
    }

    /// Sets an entry up: loaded where its address answers, as the real one.
    pub(super) fn start_entry(&mut self, id: &str) {
        let Some(at) = self.points.get(id).cloned() else {
            return;
        };
        let up = self.reachable(&at);
        let why = self.says_why;
        let e = self
            .entries
            .iter_mut()
            .find(|e| e["entry_id"] == id)
            .unwrap();
        e["state"] = json!(if up { "loaded" } else { "setup_retry" });
        e["error_reason_translation_placeholders"] = match at.rsplit_once(':') {
            Some((h, p)) if !up && why && e["domain"] == "wyoming" => {
                json!({"host": h, "port": p})
            }
            _ => Value::Null,
        };
        if up && at == HERE_MCP {
            tools_read();
        }
        self.connect();
    }

    /// Connects to the satellite through any of its entries that works.
    pub(super) fn connect(&self) {
        let muted = self
            .states
            .iter()
            .any(|e| e["entity_id"] == "switch.alfred_mute" && e["state"] == "on");
        let up = !self.body_down
            && !muted
            && self.entries.iter().any(|e| {
                e["domain"] == "wyoming"
                    && e["state"] == "loaded"
                    && self.points[e["entry_id"].as_str().unwrap()] == HERE
            });
        PRESENCE.with(|p| {
            if up {
                p.set(true);
            } else if !p.is_away() {
                p.set(false);
                p.backdate(crate::ha::presence::GRACE);
            }
        });
    }

    /// An integration of an earlier installation, pointing at `at` (the entry's id).
    pub(super) fn left_behind(&mut self, domain: &str, at: &str) -> String {
        let id = self.id();
        self.entries.push(
                json!({"entry_id": id, "domain": domain, "title": self.title.unwrap_or("Alfred"),
                "state": "loaded", "supports_reconfigure": self.reconfigure && domain == "wyoming"}),
            );
        self.points.insert(id.clone(), at.into());
        if domain == "wyoming" {
            self.add_satellite(&id);
        }
        self.start_entry(&id);
        id
    }

    pub(super) fn add_satellite(&mut self, entry: &str) {
        self.add_entity(
            entry,
            None,
            "assist_satellite.alfred",
            &format!("{entry}-assist_satellite"),
            json!({}),
        );
        self.add_entity(
            entry,
            None,
            "switch.alfred_mute",
            &format!("{entry}-mute"),
            json!({"state": "off"}),
        );
        let names = self.pipeline_names();
        self.add_entity(
            entry,
            None,
            "select.alfred_assistant",
            &format!("{entry}-pipeline"),
            json!({"state": "preferred", "attributes": {"options": names}}),
        );
        self.add_entity(entry, None, "select.alfred_vad", &format!("{entry}-vad_sensitivity"),
                json!({"state": "default", "attributes": {"options": ["default", "aggressive", "relaxed"]}}));
    }

    pub(super) fn of_domain(&self, domain: &str) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e["domain"] == domain)
            .map(|e| e["entry_id"].as_str().unwrap().to_string())
            .collect()
    }

    pub(super) fn new() -> FakeHa {
        let mut ha = FakeHa {
            admin: true,
            ..Default::default()
        };
        ha.pipelines.push(
            json!({"id": "pref", "name": "Home Assistant", "language": "it",
                "conversation_engine": DEFAULT_AGENT, "conversation_language": "it",
                "stt_engine": "stt.cloud", "stt_language": "it-IT", "tts_engine": "tts.cloud",
                "tts_language": "it-IT", "tts_voice": "v", "wake_word_entity": null,
                "wake_word_id": null, "prefer_local_intents": true}),
        );
        ha.preferred = "pref".into();
        for e in ["stt.cloud", "tts.cloud"] {
            ha.states
                .push(json!({"entity_id": e, "state": "unknown", "attributes": {}}));
        }
        ha
    }

    pub(super) fn id(&mut self) -> String {
        self.next += 1;
        format!("ID{:03}", self.next)
    }

    pub(super) fn add_entity(
        &mut self,
        entry: &str,
        sub: Option<&str>,
        entity: &str,
        uid: &str,
        state: Value,
    ) {
        self.registry
            .push(json!({"entity_id": entity, "config_entry_id": entry,
                "config_subentry_id": sub, "unique_id": uid}));
        let mut st = json!({"entity_id": entity, "state": "unknown", "attributes": {}});
        if let Value::Object(o) = state {
            for (k, v) in o {
                st[k] = v;
            }
        }
        self.states.push(st);
    }

    pub(super) fn add_ai(&mut self) -> String {
        let id = self.id();
        self.entries.push(
            json!({"entry_id": id, "domain": "google_generative_ai_conversation",
                "title": "Google Gemini", "state": "loaded",
                "supported_subentry_types": {"conversation": {}, "ai_task_data": {}}}),
        );
        id
    }

    /// An AI integration of any provider, with its own speech-to-text, voice and AI task
    /// entities (`voice`) or only an AI task (`slug` names its entities).
    pub(super) fn add_provider(
        &mut self,
        domain: &str,
        title: &str,
        slug: &str,
        voice: bool,
    ) -> String {
        let id = self.id();
        self.entries
            .push(json!({"entry_id": id, "domain": domain, "title": title,
                "state": "loaded",
                "supported_subentry_types": {"conversation": {}, "ai_task_data": {}}}));
        let mut domains = vec!["ai_task"];
        if voice {
            domains.extend(["stt", "tts"]);
        }
        for d in domains {
            let sub = self.id();
            self.add_entity(
                &id,
                Some(&sub),
                &format!("{d}.{slug}"),
                &sub,
                json!({"attributes": {"friendly_name": format!("{title} {d}")}}),
            );
        }
        id
    }

    pub(super) fn alfred(&self) -> Value {
        self.pipelines
            .iter()
            .find(|p| p["name"] == "Alfred")
            .unwrap()
            .clone()
    }

    pub(super) fn has_sub(&self, ai: &str, sub: &Value) -> bool {
        self.subs
            .get(ai)
            .is_some_and(|v| v.iter().any(|x| x["subentry_id"] == *sub))
    }

    /// The conversation entities under an AI.
    pub(super) fn agents(&self, ai: &str) -> Vec<String> {
        self.registry
            .iter()
            .filter(|e| {
                e["config_entry_id"] == ai
                    && e["entity_id"]
                        .as_str()
                        .unwrap()
                        .starts_with("conversation.")
            })
            .map(|e| e["entity_id"].as_str().unwrap().to_string())
            .collect()
    }

    pub(super) fn pipeline_names(&self) -> Vec<Value> {
        let mut o = vec![json!("preferred")];
        o.extend(self.pipelines.iter().map(|p| p["name"].clone()));
        o
    }

    pub(super) fn refresh_options(&mut self) {
        let names = self.pipeline_names();
        for st in self.states.iter_mut() {
            if st["entity_id"].as_str().unwrap().ends_with("_assistant") {
                st["attributes"]["options"] = Value::Array(names.clone());
            }
        }
    }

    pub(super) fn remove_entry(&mut self, id: &str) {
        self.entries.retain(|e| e["entry_id"] != id);
        let gone: Vec<String> = self
            .registry
            .iter()
            .filter(|e| e["config_entry_id"] == id)
            .map(|e| e["entity_id"].as_str().unwrap().to_string())
            .collect();
        self.registry.retain(|e| e["config_entry_id"] != id);
        self.states
            .retain(|s| !gone.iter().any(|g| s["entity_id"] == g.as_str()));
        self.points.remove(id);
        self.connect();
    }

    pub(super) fn current(&self, entity: &str) -> String {
        self.states
            .iter()
            .find(|s| s["entity_id"] == entity)
            .map(|s| s["state"].as_str().unwrap().to_string())
            .unwrap_or_default()
    }

    /// The tools of an MCP server that is not loaded.
    pub(super) fn is_away(&self, api: &str) -> bool {
        self.entries
            .iter()
            .any(|e| mcp_api(s(e, "entry_id")) == api && entry_state(e) != "loaded")
    }

    /// The user's own MCP server, its tools on the agent beside the body's.
    pub(super) fn add_server(&mut self, ai: &str) -> String {
        let id = self.id();
        self.entries
            .push(json!({"entry_id": id, "domain": "mcp", "title": "Other", "state": "loaded"}));
        let tools = &mut self.subs.get_mut(ai).unwrap()[0]["data"]["llm_hass_api"];
        tools.as_array_mut().unwrap().push(json!(mcp_api(&id)));
        id
    }

    pub(super) fn set_state(&mut self, entry: &str, state: &str) {
        let e = self.entries.iter_mut().find(|e| e["entry_id"] == entry);
        e.unwrap()["state"] = json!(state);
    }

    pub(super) fn agent_form(&self, ai: &str, sub: Option<&str>) -> Value {
        let data = sub
            .and_then(|id| self.subs.get(ai)?.iter().find(|x| x["subentry_id"] == id))
            .map(|x| x["data"].clone())
            .unwrap_or(json!({}));
        let field = |n: &str, req: bool| {
            let mut f = json!({"name": n, "required": req});
            if let Some(v) = data.get(n) {
                f["description"] = json!({"suggested_value": v});
            }
            f
        };
        // As the integrations do: only the tools that are there are offered, and shown as in use.
        let mut tools = field("llm_hass_api", false);
        let apis: Vec<Value> = std::iter::once("assist".to_string())
            .chain(self.of_domain("mcp").iter().map(|e| mcp_api(e)))
            .filter(|a| !self.is_away(a))
            .map(|a| json!({"value": a, "label": a}))
            .collect();
        tools["selector"] = json!({"select": {"multiple": true, "options": apis}});
        if let Some(Value::Array(shown)) = tools.pointer_mut("/description/suggested_value") {
            shown.retain(|a| !self.is_away(a.as_str().unwrap()));
        }
        let mut form = json!([
            field("name", true),
            field("prompt", false),
            tools,
            field("recommended", false)
        ]);
        if matches!(self.search.get(ai), Some(&"first" | &"refuse")) {
            let mut f = field("enable_google_search_tool", false);
            f["type"] = json!("boolean");
            f["default"] = json!(false);
            form.as_array_mut().unwrap().push(f);
        }
        form
    }

    /// The model settings form (OpenAI's shape): the switch and its refinements.
    pub(super) fn model_form(data: &Value) -> Value {
        let field = |n: &str, ty: &str, default: Value| {
            let mut f = json!({"name": n, "type": ty, "default": default});
            if let Some(v) = data.get(n) {
                f["description"] = json!({"suggested_value": v});
            }
            f
        };
        json!([
            field("chat_model", "string", json!("m-best")),
            field("reasoning_effort", "select", json!("low")),
            field("web_search", "boolean", json!(false)),
            field("web_search_context_size", "select", json!("medium")),
            field("web_search_user_location", "boolean", json!(false)),
            field("web_search_inline_citations", "boolean", json!(false))
        ])
    }
}

impl Api for FakeHa {
    fn ws(&mut self, msg: Value) -> Result<Value, String> {
        let t = msg["type"].as_str().unwrap().to_string();
        Ok(match t.as_str() {
            "auth/current_user" => json!({"is_admin": self.admin}),
            "network" => json!({"adapters": [
                {"name": "lo", "enabled": false,
                 "ipv4": [{"address": "127.0.0.1"}], "ipv6": [{"address": "::1"}]},
                {"name": "eth0", "enabled": true,
                 "ipv4": [{"address": "192.0.2.11"}], "ipv6": [{"address": "fe80::1"}]},
                {"name": "wlan0", "enabled": false, "ipv4": [{"address": "198.51.100.7"}]}
            ]}),
            "assist_pipeline/pipeline/list" => {
                json!({"pipelines": self.pipelines, "preferred_pipeline": self.preferred})
            }
            "assist_pipeline/pipeline/create" => {
                self.writes += 1;
                let mut p = msg.clone();
                p.as_object_mut().unwrap().remove("type");
                p.as_object_mut().unwrap().remove("id");
                p["id"] = json!(self.id());
                self.pipelines.push(p.clone());
                self.refresh_options();
                p
            }
            "assist_pipeline/pipeline/update" => {
                self.writes += 1;
                let id = msg["pipeline_id"].clone();
                let mut p = msg.clone();
                for k in ["type", "pipeline_id", "id"] {
                    p.as_object_mut().unwrap().remove(k);
                }
                p["id"] = id.clone();
                // A select shows its pipeline by name: renaming the first one of a name
                // that a select shows renames it there too (Home Assistant keeps its id).
                let old = self
                    .pipelines
                    .iter()
                    .find(|x| x["id"] == id)
                    .map(|x| x["name"].clone())
                    .ok_or("no pipeline")?;
                let first = self
                    .pipelines
                    .iter()
                    .find(|x| x["name"] == old)
                    .map(|x| x["id"].clone());
                if old != p["name"] && first == Some(id.clone()) {
                    for st in self.states.iter_mut() {
                        if st["state"] == old
                            && st["entity_id"]
                                .as_str()
                                .is_some_and(|e| e.starts_with("select."))
                        {
                            st["state"] = p["name"].clone();
                        }
                    }
                }
                let slot = self
                    .pipelines
                    .iter_mut()
                    .find(|x| x["id"] == id)
                    .ok_or("no pipeline")?;
                *slot = p;
                json!(null)
            }
            "assist_pipeline/pipeline/delete" => {
                self.pipelines.retain(|p| p["id"] != msg["pipeline_id"]);
                self.refresh_options();
                json!(null)
            }
            "config/entity_registry/list" => {
                self.lists += 1;
                Value::Array(self.registry.clone())
            }
            "config/entity_registry/get" => self
                .registry
                .iter()
                .find(|e| e["entity_id"] == msg["entity_id"])
                .cloned()
                .ok_or("Entity not found")?,
            "config/area_registry/list" => Value::Array(self.areas.clone()),
            "config/device_registry/list" => Value::Array(
                self.of_domain("wyoming")
                    .iter()
                    .map(|e| {
                        json!({"id": format!("dev-{e}"), "config_entries": [e],
                                        "area_id": self.in_area.get(e)})
                    })
                    .collect(),
            ),
            "config/device_registry/update" => {
                self.writes += 1;
                let e = msg["device_id"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches("dev-");
                let area = msg["area_id"].as_str().unwrap();
                self.in_area.insert(e.into(), area.into());
                json!(null)
            }
            "get_states" => Value::Array(self.states.clone()),
            "ai_task/preferences/get" => json!({"gen_data_entity_id": self.ai_task_pref}),
            "ai_task/preferences/set" => {
                self.writes += 1;
                self.ai_task_pref = msg["gen_data_entity_id"].as_str().map(String::from);
                json!({"gen_data_entity_id": self.ai_task_pref})
            }
            "tts/engine/voices" => {
                assert_eq!(msg["language"], "it-IT");
                let e = msg["engine_id"].as_str().unwrap();
                match self.voices.get(e) {
                    Some(v) => json!({"voices": v.iter().map(|id| {
                            let mut name = id.to_string();
                            name[..1].make_ascii_uppercase();
                            json!({"voice_id": id, "name": name})
                        }).collect::<Vec<_>>()}),
                    None => json!({"voices": null}),
                }
            }
            "stt/engine/list" | "tts/engine/list" => {
                let kind = &t[..3];
                assert_eq!(msg["language"], "it");
                let providers: Vec<Value> = self
                    .states
                    .iter()
                    .map(|e| e["entity_id"].as_str().unwrap())
                    .filter(|e| e.starts_with(&format!("{kind}.")))
                    .map(|e| json!({"engine_id": e, "supported_languages": ["it-IT", "it-CH"]}))
                    .collect();
                json!({"providers": providers})
            }
            "call_service" => {
                self.writes += 1;
                let e = msg["service_data"]["entity_id"].clone();
                let o = msg["service_data"]["option"].clone();
                let st = self
                    .states
                    .iter_mut()
                    .find(|s| s["entity_id"] == e)
                    .ok_or("no entity")?;
                st["state"] = o;
                json!(null)
            }
            "config_entries/subentries/list" => {
                let ai = msg["entry_id"].as_str().unwrap();
                Value::Array(self.subs.get(ai).cloned().unwrap_or_default())
            }
            "config_entries/subentries/delete" => {
                let (ai, sub) = (
                    msg["entry_id"].as_str().unwrap(),
                    msg["subentry_id"].clone(),
                );
                if !self.has_sub(ai, &sub) {
                    return Err(format!("{t}: not_found Config subentry not found"));
                }
                if self.loads_slowly {
                    self.loading.push(ai.into());
                }
                self.subs
                    .entry(ai.into())
                    .or_default()
                    .retain(|x| x["subentry_id"] != sub);
                let gone: Vec<Value> = self
                    .registry
                    .iter()
                    .filter(|e| e["config_subentry_id"] == sub)
                    .map(|e| e["entity_id"].clone())
                    .collect();
                self.registry.retain(|e| e["config_subentry_id"] != sub);
                self.states.retain(|s| !gone.contains(&s["entity_id"]));
                json!(null)
            }
            _ => return Err(format!("fake: {t}")),
        })
    }

    fn rest(
        &mut self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        let body = body.unwrap_or(Value::Null);
        let p: Vec<&str> = path
            .trim_start_matches("/api/config/config_entries/")
            .split('/')
            .collect();
        Ok((
            200,
            match (method, p.as_slice()) {
                ("GET", ["entry"]) => Value::Array(self.entries.clone()),
                ("POST", ["flow"]) if body["entry_id"].is_string() => {
                    let entry = body["entry_id"].as_str().unwrap().to_string();
                    let id = self.id();
                    let (h, p) = self.points[&entry].rsplit_once(':').unwrap();
                    let schema = json!([
                        {"name": "host", "description": {"suggested_value": h}},
                        {"name": "port",
                         "description": {"suggested_value": p.parse::<u16>().unwrap()}}
                    ]);
                    self.reconfigure_flows.insert(id.clone(), entry);
                    json!({"type": "form", "flow_id": id, "data_schema": schema})
                }
                ("POST", ["flow", id]) if self.reconfigure_flows.contains_key(*id) => {
                    let at = format!("{}:{}", body["host"].as_str().unwrap(), body["port"]);
                    if !self.reachable(&at) {
                        return Ok((
                            200,
                            json!({"type": "form", "errors": {"base": "cannot_connect"}}),
                        ));
                    }
                    let entry = self.reconfigure_flows.remove(*id).unwrap();
                    self.writes += 1;
                    self.points.insert(entry.clone(), at);
                    self.start_entry(&entry);
                    json!({"type": "abort", "reason": "reconfigure_successful"})
                }
                ("POST", ["flow"]) => {
                    let id = self.id();
                    let h = body["handler"].as_str().unwrap().to_string();
                    self.flows.insert(id.clone(), (h, None));
                    json!({"type": "form", "flow_id": id})
                }
                ("POST", ["flow", id]) => {
                    let (h, _) = self.flows.get(*id).cloned().ok_or("no flow")?;
                    let at = match h.as_str() {
                        "wyoming" if body["host"].is_null() => HERE.to_string(),
                        "wyoming" => {
                            format!("{}:{}", body["host"].as_str().unwrap(), body["port"])
                        }
                        "mcp" => body["url"].as_str().unwrap().to_string(),
                        _ => return Err("fake: handler".into()),
                    };
                    if !self.reachable(&at) {
                        return Ok((
                            200,
                            json!({"type": "form", "errors": {"base": "cannot_connect"}}),
                        ));
                    }
                    self.flows.remove(*id);
                    if h == "mcp" && self.points.values().any(|p| *p == at) {
                        return Ok((
                            200,
                            json!({"type": "abort", "reason": "already_configured"}),
                        ));
                    }
                    self.writes += 1;
                    let entry = self.left_behind(&h, &at);
                    json!({"type": "create_entry", "result": {"entry_id": entry}})
                }
                ("DELETE", ["flow", id] | ["subentries", "flow", id]) => {
                    self.flows.remove(*id);
                    self.reconfigure_flows.remove(*id);
                    self.speech_flows.remove(*id);
                    self.steps.remove(*id);
                    json!(null)
                }
                ("POST", ["entry", id, "reload"]) => {
                    self.reloads.push(id.to_string());
                    if self.readings > 0 {
                        self.readings -= 1;
                        tools_read();
                    }
                    self.start_entry(id);
                    json!(null)
                }
                ("DELETE", ["entry", id]) => {
                    self.remove_entry(id);
                    json!(null)
                }
                ("GET", ["", "api", "diagnostics", "config_entry", id]) => {
                    let (name, tool) = self
                        .servers
                        .as_ref()
                        .and_then(|s| s.get(self.points[*id].as_str()))
                        .ok_or("HTTP 404")?;
                    json!({"data": {"server": {"serverInfo": {"name": name}},
                                        "tools": [{"name": tool}]}})
                }
                ("DELETE", ["", "api", "states", id]) => {
                    self.deleted_states.push(id.to_string());
                    json!(null)
                }
                ("POST", ["subentries", "flow"])
                    if matches!(body["handler"][1].as_str(), Some("tts" | "stt")) =>
                {
                    let sub = body["subentry_id"].as_str().unwrap().to_string();
                    let data = self.speech.get(&sub).cloned().unwrap_or_else(|| {
                        if body["handler"][1] == "stt" {
                            json!({"prompt": OPENAI_STT_DEFAULT})
                        } else {
                            json!({})
                        }
                    });
                    let mut field = json!({"name": "prompt"});
                    if let Some(p) = data.get("prompt") {
                        field["description"] = json!({"suggested_value": p});
                    }
                    let id = self.id();
                    self.speech_flows.insert(id.clone(), sub);
                    json!({"type": "form", "flow_id": id, "data_schema": [field]})
                }
                ("POST", ["subentries", "flow", id]) if self.speech_flows.contains_key(*id) => {
                    let sub = self.speech_flows.remove(*id).unwrap();
                    self.speech.insert(sub, body);
                    self.writes += 1;
                    json!({"type": "abort", "reason": "reconfigure_successful"})
                }
                ("POST", ["subentries", "flow"]) => {
                    let ai = body["handler"][0].as_str().unwrap().to_string();
                    let sub = body["subentry_id"].as_str().map(String::from);
                    if sub.is_some() && !self.has_sub(&ai, &body["subentry_id"]) {
                        return Err(format!("{method} {path}: HTTP 404 no such subentry"));
                    }
                    if self.loading.contains(&ai) {
                        return Ok((200, json!({"type": "abort", "reason": "entry_not_loaded"})));
                    }
                    let id = self.id();
                    let form = self.agent_form(&ai, sub.as_deref());
                    self.flows.insert(id.clone(), (ai, sub));
                    json!({"type": "form", "flow_id": id, "data_schema": form})
                }
                ("POST", ["subentries", "flow", id]) => {
                    if self.refuses {
                        return Err(format!("{method} {path}: HTTP 500"));
                    }
                    let sent = body["llm_hass_api"].as_array().into_iter().flatten();
                    if let Some(a) = sent.filter_map(Value::as_str).find(|a| self.is_away(a)) {
                        return Err(format!("HTTP 400 not an option: {a}"));
                    }
                    let (ai, sub) = self.flows.remove(*id).ok_or("no flow")?;
                    let mut body = body;
                    let mode = self.search.get(&ai).copied().unwrap_or("");
                    if let Some(mut first) = self.steps.remove(*id) {
                        // The model settings: merged into the first form's data.
                        for (k, v) in body.as_object().unwrap() {
                            first[k] = v.clone();
                        }
                        body = first;
                    } else if mode == "model" && body["recommended"] == false {
                        let old = sub
                            .as_ref()
                            .and_then(|s| self.subs[&ai].iter().find(|x| &x["subentry_id"] == s))
                            .map(|x| x["data"].clone())
                            .unwrap_or(json!({}));
                        self.steps.insert(id.to_string(), body);
                        self.flows.insert(id.to_string(), (ai, sub));
                        return Ok((
                            200,
                            json!({"type": "form", "flow_id": id, "errors": {},
                                "data_schema": FakeHa::model_form(&old)}),
                        ));
                    } else if mode == "refuse"
                        && body["enable_google_search_tool"] == true
                        && body["llm_hass_api"]
                            .as_array()
                            .is_some_and(|a| !a.is_empty())
                    {
                        let form = self.agent_form(&ai, sub.as_deref());
                        self.flows.insert(id.to_string(), (ai, sub));
                        return Ok((
                            200,
                            json!({"type": "form", "flow_id": id, "data_schema": form,
                                "errors": {"enable_google_search_tool": "invalid_google_search_option"}}),
                        ));
                    }
                    self.writes += 1;
                    match sub {
                        Some(sub) => {
                            let x = self
                                .subs
                                .get_mut(&ai)
                                .unwrap()
                                .iter_mut()
                                .find(|x| x["subentry_id"] == sub)
                                .unwrap();
                            x["data"] = body;
                            json!({"type": "abort", "reason": "reconfigure_successful"})
                        }
                        None => {
                            let sub = self.id();
                            let title = body["name"].clone();
                            self.subs
                                .entry(ai.clone())
                                .or_default()
                                .push(json!({"subentry_id": sub,
                                "subentry_type": "conversation", "title": title, "data": body}));
                            // Home Assistant's entity ids are unique: "_2" while the
                            // first is still there.
                            let mut entity = "conversation.alfred".to_string();
                            for n in 2.. {
                                if !self
                                    .states
                                    .iter()
                                    .any(|s| s["entity_id"] == entity.as_str())
                                {
                                    break;
                                }
                                entity = format!("conversation.alfred_{n}");
                            }
                            self.add_entity(&ai, Some(&sub), &entity, &sub, json!({}));
                            json!({"type": "create_entry"})
                        }
                    }
                }
                _ => return Err(format!("fake: {method} {path}")),
            },
        ))
    }
}

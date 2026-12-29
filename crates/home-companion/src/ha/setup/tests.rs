// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::agent::OPENAI_STT_DEFAULT;
use super::worker::{ByItself, attention, background};
use super::*;

#[test]
fn instructions_are_ours_until_the_user_edits_them() {
    let ours = agent_prompt(Path::new("/nonexistent"), "en", "Alfred");
    assert!(prompt_is_ours(&ours, &ours));
    assert!(!prompt_is_ours("Be brief.", &ours));
    // Before the body kept a copy: 0.2's template, by its tools and memory sensor; a current
    // one without a copy is not judged the body's (it may be the user's).
    assert!(prompt_is_ours(
        "Usa home_control.\n{{ state_attr('sensor.alfred_memoria', 'profile') }}",
        ""
    ));
    assert!(!prompt_is_ours(&ours, ""));
    assert!(!prompt_is_ours("You are a pirate.", ""));
}

#[test]
fn the_transcriptions_own_prompt_is_told_from_what_is_said() {
    // Each language's of the body, and the integration's own.
    for lang in locale::available(&locale::repo_locales()) {
        let hint = speech_hints(&lang).map_or(OPENAI_STT_DEFAULT, |h| h.1);
        assert!(is_speech_hint(hint), "{lang}");
    }
    assert!(is_speech_hint(
        " trascrivi in italiano, comandi per un assistente di casa in italiano\n"
    ));
    // Its last sentence alone, as it came back on 28/12.
    for hint in [
        "Comandi per un assistente di casa in italiano.",
        "Opdrachten voor een huisassistent in het Nederlands",
        "Befehle für einen Hausassistenten auf Deutsch.",
    ] {
        assert!(is_speech_hint(hint), "{hint}");
    }
    for said in [
        "",
        "...",
        "Trascrivi in italiano.",
        "Trascrivi in italiano la lista della spesa.",
        "Comandi per un assistente di casa",
        "Schreibe auf Deutsch.",
        "Comandi per un assistente di casa in italiano, elencameli.",
        "Trascrivi in italiano. Comandi per un assistente di casa in italiano. Accendi la luce.",
    ] {
        assert!(!is_speech_hint(said), "{said}");
    }
}

use std::collections::HashMap;

/// A small Home Assistant in memory: config entries, subentries, flows, the entity registry,
/// states and pipelines, enough for the setup's calls.
#[derive(Default)]
struct FakeHa {
    admin: bool,
    entries: Vec<Value>,
    subs: HashMap<String, Vec<Value>>,
    registry: Vec<Value>,
    states: Vec<Value>,
    pipelines: Vec<Value>,
    preferred: String,
    flows: HashMap<String, (String, Option<String>)>,
    next: u32,
    reloads: Vec<String>,
    /// States deleted (`DELETE /api/states/…`).
    deleted_states: Vec<String>,
    writes: u32,
    /// How often the whole entity registry was read.
    lists: u32,
    /// The name of the body whose entries are being made (None: "Alfred").
    title: Option<&'static str>,
    areas: Vec<Value>,
    /// The satellite's area, by Wyoming entry.
    in_area: HashMap<String, String>,
    ai_task_pref: Option<String>,
    /// The timbres of a voice engine (`tts/engine/voices`).
    voices: HashMap<String, Vec<&'static str>>,
    /// Where an AI keeps its web search switch: "first" (the first form), "model" (the
    /// model settings, shown when not recommended), "refuse" (first form, refused with
    /// tools attached); none = no switch.
    search: HashMap<String, &'static str>,
    /// A flow on its second form: the first form's data.
    steps: HashMap<String, Value>,
    /// The data of voice and transcription subentries ("tts"/"stt"), by subentry, and
    /// their open reconfigure flows.
    speech: HashMap<String, Value>,
    speech_flows: HashMap<String, String>,
    /// Where each Wyoming ("host:port") and MCP (url) entry points.
    points: HashMap<String, String>,
    /// Another body with the same name, alive at this address.
    other_body: Option<&'static str>,
    /// The body cannot be reached (a firewall, its network).
    body_down: bool,
    /// The Wyoming integration can be reconfigured (Home Assistant 2027).
    reconfigure: bool,
    reconfigure_flows: HashMap<String, String>,
    /// A failed setup says which address it tried.
    says_why: bool,
    /// The body's tools are read by something else during each of the next reloads, whatever
    /// they reload (Home Assistant's own reading, a tool it calls).
    readings: u32,
    /// Home Assistant tells what an MCP server said of itself (2026.11): the servers' names
    /// and one of their tools, by url. None: it does not.
    servers: Option<HashMap<&'static str, (&'static str, &'static str)>>,
}

const HERE: &str = "192.0.2.7:10700";
const HERE_MCP: &str = "http://192.0.2.7:10701/mcp";
const OLD: &str = "192.0.2.99:10700";
const OLD_MCP: &str = "http://192.0.2.99:10701/mcp";

thread_local! {
    /// Whether the fake is connected to the satellite (a test has its own thread), away
    /// for long at first.
    static PRESENCE: Presence = Presence::away_for(super::super::presence::GRACE);
    /// When the body's tools were last read, as its brain says: a count, or the real time.
    static LISTED: std::cell::Cell<u64> = const { std::cell::Cell::new(1_800_000_000) };
    static REAL_TIME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn tools_read() {
    let real = REAL_TIME.with(|r| r.get()).then(auth::now_secs);
    LISTED.with(|l| l.set(real.unwrap_or(l.get() + 1)));
}

impl FakeHa {
    fn reachable(&self, at: &str) -> bool {
        (!self.body_down && at.contains("192.0.2.7:"))
            || self.other_body.is_some_and(|h| at.contains(h))
    }

    /// Sets an entry up: loaded where its address answers, as the real one.
    fn start_entry(&mut self, id: &str) {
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
    fn connect(&self) {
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
                p.backdate(super::super::presence::GRACE);
            }
        });
    }

    /// An integration of an earlier installation, pointing at `at` (the entry's id).
    fn left_behind(&mut self, domain: &str, at: &str) -> String {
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

    fn add_satellite(&mut self, entry: &str) {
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

    fn of_domain(&self, domain: &str) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e["domain"] == domain)
            .map(|e| e["entry_id"].as_str().unwrap().to_string())
            .collect()
    }

    fn new() -> FakeHa {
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

    fn id(&mut self) -> String {
        self.next += 1;
        format!("ID{:03}", self.next)
    }

    fn add_entity(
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

    fn add_ai(&mut self) -> String {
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
    fn add_provider(&mut self, domain: &str, title: &str, slug: &str, voice: bool) -> String {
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

    fn alfred(&self) -> Value {
        self.pipelines
            .iter()
            .find(|p| p["name"] == "Alfred")
            .unwrap()
            .clone()
    }

    fn has_sub(&self, ai: &str, sub: &Value) -> bool {
        self.subs
            .get(ai)
            .is_some_and(|v| v.iter().any(|x| x["subentry_id"] == *sub))
    }

    /// The conversation entities under an AI.
    fn agents(&self, ai: &str) -> Vec<String> {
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

    fn pipeline_names(&self) -> Vec<Value> {
        let mut o = vec![json!("preferred")];
        o.extend(self.pipelines.iter().map(|p| p["name"].clone()));
        o
    }

    fn refresh_options(&mut self) {
        let names = self.pipeline_names();
        for st in self.states.iter_mut() {
            if st["entity_id"].as_str().unwrap().ends_with("_assistant") {
                st["attributes"]["options"] = Value::Array(names.clone());
            }
        }
    }

    fn remove_entry(&mut self, id: &str) {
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

    fn current(&self, entity: &str) -> String {
        self.states
            .iter()
            .find(|s| s["entity_id"] == entity)
            .map(|s| s["state"].as_str().unwrap().to_string())
            .unwrap_or_default()
    }

    /// The tools of an MCP server that is not loaded.
    fn is_away(&self, api: &str) -> bool {
        self.entries
            .iter()
            .any(|e| mcp_api(s(e, "entry_id")) == api && entry_state(e) != "loaded")
    }

    /// The user's own MCP server, its tools on the agent beside the body's.
    fn add_server(&mut self, ai: &str) -> String {
        let id = self.id();
        self.entries
            .push(json!({"entry_id": id, "domain": "mcp", "title": "Other", "state": "loaded"}));
        let tools = &mut self.subs.get_mut(ai).unwrap()[0]["data"]["llm_hass_api"];
        tools.as_array_mut().unwrap().push(json!(mcp_api(&id)));
        id
    }

    fn set_state(&mut self, entry: &str, state: &str) {
        let e = self.entries.iter_mut().find(|e| e["entry_id"] == entry);
        e.unwrap()["state"] = json!(state);
    }

    fn agent_form(&self, ai: &str, sub: Option<&str>) -> Value {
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
    fn model_form(data: &Value) -> Value {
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
                    let id = self.id();
                    let form = self.agent_form(&ai, sub.as_deref());
                    self.flows.insert(id.clone(), (ai, sub));
                    json!({"type": "form", "flow_id": id, "data_schema": form})
                }
                ("POST", ["subentries", "flow", id]) => {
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

fn body() -> Body {
    Body {
        name: "Alfred".into(),
        host: "192.0.2.7".into(),
        wyoming_port: 10700,
        mcp_port: 10701,
        prompt: "Sei Alfred.".into(),
        choice: Choice::default(),
        room: String::new(),
        voices: Vec::new(),
        language: "it".into(),
        presence: PRESENCE.with(Clone::clone),
    }
}

fn brain() -> Option<BrainInfo> {
    Some(BrainInfo {
        tools_listed_at: LISTED.with(|l| l.get()),
        tools_hash: "abc".into(),
        name: String::new(),
    })
}

fn level(rows: &[Row], id: &str) -> (Level, String) {
    let r = rows.iter().find(|r| r.id == id).unwrap();
    (r.level, r.key.clone())
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "home-companion-setup-{name}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d.join(STATE_FILE)
}

fn run(ha: &mut FakeHa, st: &mut State, file: &Path, scope: Scope) -> Vec<Row> {
    repair(ha, st, file, &body(), brain, scope, &mut |_| {}).unwrap()
}

/// A choice on the screen, as the thread does it: chosen, then a repair.
fn pick(ha: &mut FakeHa, st: &mut State, file: &Path, b: &mut Body, kind: &str, id: &str) {
    choose(ha, st, &mut b.choice, kind, id).unwrap();
    repair(ha, st, file, b, brain, Scope::Missing, &mut |_| {}).unwrap();
}

/// A second device with the same character: the room is its own, never the first one's, and the
/// setup leaves the first one's things alone. Two in one room are numbered.
#[test]
fn a_second_device_in_its_room_leaves_the_first_alone() {
    let mut ha = FakeHa::new();
    ha.add_ai();
    ha.areas = vec![
        json!({"area_id": "study", "name": "Study"}),
        json!({"area_id": "kitchen", "name": "Kitchen"}),
    ];
    let file = tmp("second");
    let settings = crate::settings::Settings::in_dir(file.parent().unwrap());
    let _ = std::fs::remove_file(&settings.path);
    let set_up = |ha: &mut FakeHa, st: &mut State, b: &Body| {
        repair(ha, st, &file, b, brain, Scope::Missing, &mut |_| {}).unwrap();
    };
    let mut first = State::default();
    set_up(&mut ha, &mut first, &body());
    ha.in_area
        .insert(first.wyoming_entry.clone(), "study".into());
    let entries = ha.entries.clone();
    let pipelines = ha.pipelines.clone();

    // The second one, new: at another address, nobody connected to it.
    PRESENCE.with(|p| p.set(false));
    let mut st = State::default();
    let mut b = Body {
        host: "192.0.2.77".into(),
        ..body()
    };
    assert_eq!(choices(&mut ha, &st, &b).unwrap().current.room, "");
    assert!(choose_room(&mut ha, &mut st, &mut b, &settings, "study").unwrap());
    assert_eq!(settings.room().unwrap().called, "Study");
    b.name = "Alfred Study".into();
    ha.title = Some("Alfred Study");
    set_up(&mut ha, &mut st, &b);
    assert_ne!(st.wyoming_entry, first.wyoming_entry);
    assert_ne!(st.mcp_entry, first.mcp_entry);
    assert_ne!(st.agent_sub, first.agent_sub);
    for e in &entries {
        assert!(ha.entries.contains(e), "{e}");
    }
    for p in &pipelines {
        assert!(ha.pipelines.contains(p), "{p}");
    }

    // A third one in the same room.
    PRESENCE.with(|p| p.set(false));
    let mut third = Body {
        host: "192.0.2.78".into(),
        ..body()
    };
    let _ = std::fs::remove_file(&settings.path);
    assert!(
        choose_room(
            &mut ha,
            &mut State::default(),
            &mut third,
            &settings,
            "study"
        )
        .unwrap()
    );
    assert_eq!(settings.room().unwrap().called, "Study 2");
}

/// The first setup does not start before the room is chosen or left out.
#[test]
fn the_first_setup_waits_for_the_room() {
    let mut ha = FakeHa::new();
    let file = tmp("room-wanted");
    let settings = crate::settings::Settings::in_dir(file.parent().unwrap());
    let _ = std::fs::remove_file(&settings.path);
    let mut st = State::default();
    assert!(!room_wanted(&mut ha, &st, &settings), "no areas");
    ha.areas = vec![json!({"area_id": "kitchen", "name": "Kitchen"})];
    assert!(room_wanted(&mut ha, &st, &settings));
    settings.save_room_left_out(true);
    assert!(!room_wanted(&mut ha, &st, &settings));
    settings.save_room_left_out(false);
    PRESENCE.with(|p| p.set(false));
    assert!(choose_room(&mut ha, &mut st, &mut body(), &settings, "kitchen").unwrap());
    assert!(!room_wanted(&mut ha, &st, &settings));
    let _ = std::fs::remove_file(&settings.path);
    st.configured = true;
    assert!(!room_wanted(&mut ha, &st, &settings));
}

/// Accepted in Home Assistant with the plain name, then given a room: the same entry, not a
/// second one for the same satellite.
#[test]
fn an_entry_from_before_the_room_is_found_by_its_address() {
    let mut ha = FakeHa::new();
    ha.reconfigure = true;
    let b = Body {
        name: "Alfred Kitchen".into(),
        ..body()
    };
    let other = ha.left_behind("wyoming", "192.0.2.77:10700");
    let mine = ha.left_behind("wyoming", &address::satellite_address(&b));
    PRESENCE.with(|p| p.set(true));
    let mut st = State::default();
    let seen = read(&mut ha).unwrap();
    address::wyoming(&mut ha, &seen, &mut st, &b).unwrap();
    assert_eq!(st.wyoming_entry, mine);
    assert!(!st.wyoming_ours);
    assert_eq!(ha.of_domain("wyoming"), [other, mine]);
}

/// A device set up in its room.
#[test]
fn the_room_names_a_new_device_and_moves_one_set_up() {
    let mut ha = FakeHa::new();
    ha.add_ai();
    ha.areas = vec![
        json!({"area_id": "study", "name": "Study"}),
        json!({"area_id": "kitchen", "name": "Kitchen"}),
    ];
    let file = tmp("room");
    let settings = crate::settings::Settings::in_dir(file.parent().unwrap());
    let _ = std::fs::remove_file(&settings.path);
    let mut st = State::default();
    let mut b = body();
    let c = choices(&mut ha, &st, &b).unwrap();
    assert_eq!(c.room[0].name, "Kitchen", "by name");
    assert_eq!(c.current.room, "");
    // Not set up yet: in the name, nothing written in Home Assistant.
    let writes = ha.writes;
    assert!(choose_room(&mut ha, &mut st, &mut b, &settings, "nowhere").is_err());
    assert!(choose_room(&mut ha, &mut st, &mut b, &settings, "kitchen").unwrap());
    assert_eq!(ha.writes, writes);
    assert_eq!(settings.room().unwrap().called, "Kitchen");
    b.name = "Alfred Kitchen".into();
    ha.title = Some("Alfred Kitchen");
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert!(st.configured);
    let entry = st.wyoming_entry.clone();
    assert_eq!(ha.in_area[&entry], "kitchen");
    assert!(ha.pipelines.iter().any(|p| p["name"] == "Alfred Kitchen"));
    // Moved in Home Assistant: it stays there, and the screen says so.
    ha.in_area.insert(entry.clone(), "study".into());
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(ha.in_area[&entry], "study");
    assert_eq!(choices(&mut ha, &st, &b).unwrap().current.room, "study");
    // Moved on the screen: the area follows, the name stays.
    assert!(!choose_room(&mut ha, &mut st, &mut b, &settings, "kitchen").unwrap());
    assert_eq!(ha.in_area[&entry], "kitchen");
    assert!(!choose_room(&mut ha, &mut st, &mut b, &settings, "study").unwrap());
    let r = settings.room().unwrap();
    assert_eq!((r.name.as_str(), r.called.as_str()), ("Study", "Kitchen"));
}

#[test]
fn the_ai_the_speech_to_text_and_the_voice_are_the_users_choice() {
    let mut ha = FakeHa::new();
    let gemini = ha.add_provider(
        "google_generative_ai_conversation",
        "Google Gemini",
        "gemini",
        true,
    );
    let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
    let claude = ha.add_provider("anthropic", "Claude", "claude", false);
    let file = tmp("choice");
    let mut st = State::default();
    let mut b = body();
    // Nothing chosen: as before, the first AI and the preferred pipeline's voice.
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(st.ai_entry, gemini);
    assert_eq!(ha.alfred()["stt_engine"], "stt.cloud");
    assert_eq!(ha.ai_task_pref, None, "no choice, nothing touched");
    let c = choices(&mut ha, &st, &b).unwrap();
    let ids = |v: &[Pick]| v.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&c.ai), [gemini.clone(), openai.clone(), claude.clone()]);
    assert_eq!(
        ids(&c.stt),
        ["stt.gemini", "stt.openai", "stt.cloud"],
        "every stt.* Home Assistant has, by name"
    );
    assert_eq!(c.current.ai, gemini);
    assert_eq!(c.current.stt, "stt.cloud");
    assert_eq!(c.current_name("ai"), "Google Gemini");

    // OpenAI: the agent moves, the pipeline follows with OpenAI's own stt and tts.
    pick(&mut ha, &mut st, &file, &mut b, "ai", &openai);
    assert_eq!(
        b.choice,
        Choice {
            ai: openai.clone(),
            stt: "stt.openai".into(),
            tts: "tts.openai".into(),
            voice: String::new(),
            ..Default::default()
        }
    );
    assert_eq!(st.ai_entry, openai);
    assert!(ha.agents(&gemini).is_empty(), "the old agent is removed");
    assert!(ha.subs[&gemini].is_empty());
    assert!(st.retired_agents.is_empty());
    let agent = ha.agents(&openai);
    assert_eq!(agent.len(), 1);
    let p = ha.alfred();
    assert_eq!(p["conversation_engine"], agent[0].as_str());
    assert_eq!(
        (p["stt_engine"].as_str(), p["stt_language"].as_str()),
        (Some("stt.openai"), Some("it-IT"))
    );
    assert_eq!(p["tts_engine"], "tts.openai");
    assert_eq!(p["tts_voice"], Value::Null, "the engine's default voice");
    assert_eq!(p["prefer_local_intents"], false);
    assert_eq!(ha.ai_task_pref.as_deref(), Some("ai_task.openai"));
    let sub = &ha.subs[&openai][0];
    assert_eq!(sub["data"]["prompt"], "Sei Alfred.");
    assert_eq!(
        sub["data"]["llm_hass_api"],
        json!([format!("mcp-{}", st.mcp_entry)])
    );
    let rows = check(&mut ha, &st, &b, brain);
    for id in ["ai", "agent", "pipeline", "ai_task"] {
        assert_eq!(level(&rows, id).0, Level::Ok, "{id}: {rows:?}");
    }
    assert_eq!(State::load(&file), st);

    // An AI without voices of its own: the agent moves, stt and tts stay.
    pick(&mut ha, &mut st, &file, &mut b, "ai", &claude);
    assert!(ha.agents(&openai).is_empty());
    let p = ha.alfred();
    assert_eq!(p["conversation_engine"], ha.agents(&claude)[0].as_str());
    assert_eq!(p["stt_engine"], "stt.openai");
    assert_eq!(p["tts_engine"], "tts.openai");
    assert_eq!(
        ha.ai_task_pref.as_deref(),
        Some("ai_task.claude"),
        "set by the body: it follows"
    );

    // Back to Gemini.
    pick(&mut ha, &mut st, &file, &mut b, "ai", &gemini);
    assert!(ha.agents(&claude).is_empty());
    let p = ha.alfred();
    assert_eq!(p["conversation_engine"], ha.agents(&gemini)[0].as_str());
    assert_eq!(p["stt_engine"], "stt.gemini");

    // The preferred pipeline's engine: its own language and voice.
    pick(&mut ha, &mut st, &file, &mut b, "tts", "tts.cloud");
    let p = ha.alfred();
    assert_eq!(
        (p["tts_engine"].as_str(), p["tts_voice"].as_str()),
        (Some("tts.cloud"), Some("v"))
    );
    assert_eq!(p["stt_engine"], "stt.gemini", "only the voice changed");

    // A change made later in Home Assistant stays.
    let mut changed = ha.alfred();
    changed["stt_engine"] = json!("stt.cloud");
    changed["type"] = json!("assist_pipeline/pipeline/update");
    changed["pipeline_id"] = changed["id"].clone();
    ha.ws(changed).unwrap();
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(ha.alfred()["stt_engine"], "stt.cloud");

    // The user's own AI task stays.
    ha.ai_task_pref = Some("ai_task.openai".into());
    pick(&mut ha, &mut st, &file, &mut b, "ai", &claude);
    assert_eq!(ha.ai_task_pref.as_deref(), Some("ai_task.openai"));
    pick(&mut ha, &mut st, &file, &mut b, "ai", &gemini);

    // Unlink: the user's three AIs, nothing else.
    ha.ai_task_pref = Some(st.ai_task_set.clone());
    assert!(unlink(&mut ha, &st, "Alfred").is_empty());
    assert_eq!(ha.entries.len(), 3);
    assert!(ha.subs.values().all(|v| v.is_empty()));
    assert_eq!(ha.pipelines.len(), 1);
    assert_eq!(ha.ai_task_pref, None);
}

#[test]
fn the_voice_is_chosen_among_the_engines_and_follows_it() {
    let mut ha = FakeHa::new();
    let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
    let gemini = ha.add_provider(
        "google_generative_ai_conversation",
        "Google Gemini",
        "gemini",
        true,
    );
    ha.voices
        .insert("tts.openai".into(), vec!["marin", "cedar", "onyx"]);
    ha.voices
        .insert("tts.gemini".into(), vec!["kore", "charon"]);
    ha.voices.insert("tts.cloud".into(), vec!["v"]);
    let file = tmp("voice");
    let mut st = State::default();
    let mut b = body();
    choose(&mut ha, &mut st, &mut b.choice, "ai", &openai).unwrap();
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(ha.alfred()["tts_voice"], Value::Null, "no character voices");

    // The engine's voices, in Home Assistant's order; none chosen = its default.
    let c = choices(&mut ha, &st, &b).unwrap();
    let ids = |v: &[Pick]| v.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&c.voice), ["marin", "cedar", "onyx"]);
    assert_eq!(c.voice[1].name, "Cedar");
    assert_eq!(c.current.voice, "");

    // A voice picked on the screen goes into the pipeline, once.
    pick(&mut ha, &mut st, &file, &mut b, "voice", "onyx");
    assert_eq!(b.choice.voice, "onyx");
    assert_eq!(ha.alfred()["tts_voice"], "onyx");
    assert_eq!(ha.alfred()["tts_engine"], "tts.openai", "the engine stays");
    assert_eq!(
        choices(&mut ha, &st, &b).unwrap().current_name("voice"),
        "Onyx"
    );
    // The reflexes speak with the pipeline's voice.
    let speech = choices(&mut ha, &st, &b).unwrap().speech.unwrap();
    assert_eq!(
        (speech.engine.as_str(), speech.voice.as_str()),
        ("tts.openai", "onyx")
    );
    let mut changed = ha.alfred();
    changed["tts_voice"] = json!("marin");
    changed["type"] = json!("assist_pipeline/pipeline/update");
    changed["pipeline_id"] = changed["id"].clone();
    ha.ws(changed).unwrap();
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        ha.alfred()["tts_voice"],
        "marin",
        "changed in Home Assistant: stays"
    );

    // Another engine: the voice chosen for the old one is forgotten.
    pick(&mut ha, &mut st, &file, &mut b, "tts", "tts.gemini");
    assert_eq!(b.choice.voice, "");
    let p = ha.alfred();
    assert_eq!(
        (p["tts_engine"].as_str(), p["tts_voice"].as_str()),
        (Some("tts.gemini"), None),
        "the engine's default"
    );
    assert_eq!(
        ids(&choices(&mut ha, &st, &b).unwrap().voice),
        ["kore", "charon"]
    );
    // A voice the engine does not have is not sent.
    pick(&mut ha, &mut st, &file, &mut b, "voice", "onyx");
    assert_eq!(ha.alfred()["tts_voice"], Value::Null);
    assert_eq!(st.applied_voice, "onyx", "tried once");

    // An engine with one voice: nothing to choose.
    pick(&mut ha, &mut st, &file, &mut b, "ai", &gemini);
    pick(&mut ha, &mut st, &file, &mut b, "tts", "tts.cloud");
    assert_eq!(choices(&mut ha, &st, &b).unwrap().voice.len(), 1);
    assert_eq!(State::load(&file), st);
}

#[test]
fn the_characters_voice_when_the_body_sets_the_engine() {
    let mut ha = FakeHa::new();
    let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
    ha.voices
        .insert("tts.openai".into(), vec!["marin", "cedar", "onyx"]);
    ha.voices.insert("tts.cloud".into(), vec!["v", "w"]);
    let file = tmp("voice-character");
    let mut st = State::default();
    let mut b = Body {
        voices: vec!["charon".into(), "onyx".into(), "cedar".into()],
        ..body()
    };
    // The pipeline made with the preferred one's engine: the first of the character's it has
    // (none here: the preferred pipeline's voice stays).
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(ha.alfred()["tts_voice"], "v");
    // Another engine put in by the body: the character's.
    pick(&mut ha, &mut st, &file, &mut b, "ai", &openai);
    assert_eq!(ha.alfred()["tts_voice"], "onyx");
    // The user's choice wins.
    pick(&mut ha, &mut st, &file, &mut b, "voice", "marin");
    assert_eq!(ha.alfred()["tts_voice"], "marin");
    // Without a choice and with the pipeline in place, the body leaves the voice alone.
    b.choice.voice.clear();
    st.applied_voice.clear();
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(ha.alfred()["tts_voice"], "marin");

    // A new pipeline with an engine that has one of the character's voices.
    let mut ha = FakeHa::new();
    ha.voices.insert("tts.cloud".into(), vec!["v", "cedar"]);
    let mut st = State::default();
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(ha.alfred()["tts_voice"], "cedar");
}

#[test]
fn instructions_of_0_2_become_the_memory_ones() {
    // P5: the agent with 0.2's instructions (from before the body kept a copy) gets the new
    // ones, which read sensor.alfred_memory; instructions the user wrote are left alone.
    let file = tmp("prompt-0.2");
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    let old = "Usa home_control.\n{{ state_attr('sensor.alfred_memoria', 'profile') or 'ancora niente' }}";
    ha.subs.get_mut(&ai).unwrap()[0]["data"]["prompt"] = json!(old);
    st.prompt_written.clear();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters/alfred");
    let newer = Body {
        prompt: agent_prompt(&dir, "it", "Alfred"),
        ..body()
    };
    assert_eq!(refresh_prompt(&mut ha, &mut st, &newer), Ok(Step::Done));
    let now = ha.subs[&ai][0]["data"]["prompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(now.contains("sensor.alfred_memory'"), "{now}");
    // Edited by the user: left.
    ha.subs.get_mut(&ai).unwrap()[0]["data"]["prompt"] = json!("Sei un pirata.");
    assert_eq!(refresh_prompt(&mut ha, &mut st, &newer), Ok(Step::Nothing));
    assert_eq!(ha.subs[&ai][0]["data"]["prompt"], "Sei un pirata.");
}

#[test]
fn newer_instructions_reach_an_agent_with_model_settings() {
    // OpenAI's agent not on the recommended settings: its form has a second page (the
    // model); the newer instructions go through it, the model settings kept.
    let file = tmp("prompt-model");
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    ha.search.insert(ai.clone(), "model");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(ha.subs[&ai][0]["data"]["recommended"], false);
    let newer = Body {
        prompt: "Sei Alfred, dai del Lei.".into(),
        ..body()
    };
    assert_eq!(refresh_prompt(&mut ha, &mut st, &newer), Ok(Step::Done));
    let d = &ha.subs[&ai][0]["data"];
    assert_eq!(d["prompt"], "Sei Alfred, dai del Lei.");
    assert_eq!(d["reasoning_effort"], "low", "the model page as it was");
    assert_eq!(d["web_search"], true);
    assert!(
        ha.flows.is_empty() && ha.steps.is_empty(),
        "no flow left open"
    );
}

/// A form does not show the tools of a server that is not loaded, and what it does not show
/// would be lost: the instructions wait, and are written when it is back.
#[test]
fn newer_instructions_never_cost_the_agent_its_tools() {
    for search in ["", "model"] {
        let file = tmp("prompt-away");
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        ha.search.insert(ai.clone(), search);
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        let other = ha.add_server(&ai);
        let newer = Body {
            prompt: "Sei Alfred, dai del Lei.".into(),
            ..body()
        };
        for (away, title) in [(other, "Other"), (st.mcp_entry.clone(), "Alfred")] {
            ha.subs.get_mut(&ai).unwrap()[0]["data"]["prompt"] = json!("Sei Alfred.");
            st.prompt_written = "Sei Alfred.".into();
            let before = ha.subs[&ai][0]["data"].clone();
            ha.set_state(&away, "setup_retry");
            let step = refresh_prompt(&mut ha, &mut st, &newer);
            assert_eq!(step, Ok(Step::Waits(title.into())));
            assert_eq!(ha.subs[&ai][0]["data"], before);
            assert_eq!(st.prompt_written, "Sei Alfred.");
            assert!(ha.flows.is_empty(), "no flow left open");

            ha.set_state(&away, "loaded");
            assert_eq!(refresh_prompt(&mut ha, &mut st, &newer), Ok(Step::Done));
            let mut want = before;
            want["prompt"] = json!(newer.prompt);
            assert_eq!(ha.subs[&ai][0]["data"], want);
            assert_eq!(st.prompt_written, newer.prompt);
        }
    }
}

/// The body's tools (after their integration was made again) and the web search wait too; the
/// repair goes on without them, and whatever comes next finds them still to be done.
#[test]
fn a_repair_never_costs_the_agent_its_tools() {
    let (mut ha, mut st, file, ai) = with_ai("agent-away");
    let own = json!(mcp_api(&st.mcp_entry));
    let other = ha.add_server(&ai);
    let both = json!([own, mcp_api(&other)]);
    ha.search.insert(ai.clone(), "model");
    ha.set_state(&other, "setup_retry");

    st.web_search_done = false;
    let before = ha.subs[&ai][0]["data"].clone();
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(level(&rows, "agent").0, Level::Ok, "{rows:?}");
    assert_eq!(ha.subs[&ai][0]["data"], before);
    assert!(!st.web_search_done && st.agent_waits == "Other");
    run(&mut ha, &mut st, &file, Scope::Row("agent".into()));
    assert_eq!(ha.subs[&ai][0]["data"], before);
    assert!(st.retool && State::load(&file) == st);
    assert!(ha.flows.is_empty() && ha.steps.is_empty());

    ha.set_state(&other, "loaded");
    run(&mut ha, &mut st, &file, Scope::Missing);
    let d = &ha.subs[&ai][0]["data"];
    assert_eq!(
        (&d["llm_hass_api"], &d["web_search"]),
        (&both, &json!(true))
    );
    assert!(!st.retool && st.web_search_done && st.agent_waits.is_empty());

    // "Only its own room" takes the others off, there or not.
    ha.set_state(&other, "setup_retry");
    set_only_tools(&mut ha, &ai, &st.agent_sub, &st.mcp_entry).unwrap();
    assert_eq!(ha.subs[&ai][0]["data"]["llm_hass_api"], json!([own]));
}

/// The thread tries again by itself what waited, and calls nobody for it.
#[test]
fn what_waits_for_a_server_is_written_when_it_is_back() {
    let (ha, url, file, ai) = sealed_on_the_network("agent-again");
    let other = ha.lock().unwrap().add_server(&ai);
    ha.lock().unwrap().set_state(&other, "setup_retry");
    let presence = Presence::default();
    presence.set(true);
    let mut cfg = config_on(&url, &file, &presence);
    cfg.prompt = "Sei Alfred, dai del Lei.".into();
    let (ev, told) = channel();
    let mut st = State::load(&file);
    background(&cfg, &mut st, &mut Unsaved::default(), true, &ev);
    assert_eq!(State::load(&file).agent_waits, "Other");
    let told: Vec<_> = told.try_iter().collect();
    assert!(told.contains(&SetupEvent::Attention(false)), "{told:?}");

    let (ev, told) = channel();
    let (t, wall) = (Instant::now(), auth::now_secs());
    let mut by_itself = ByItself::new(t);
    by_itself.first_done = true;
    let mut turn = |s: u64| {
        let mut st = State::load(&file);
        let now = (t + Duration::from_secs(s), wall + s);
        by_itself.turn(&cfg, &mut st, &mut Unsaved::default(), &ev, now);
        let d = ha.lock().unwrap().subs[&ai][0]["data"].clone();
        (d["prompt"] == cfg.prompt.as_str(), State::load(&file))
    };
    // Tried at 90, and still away.
    for s in [60, 90] {
        let (written, st) = turn(s);
        assert!(!written && st.agent_waits == "Other");
    }
    ha.lock().unwrap().set_state(&other, "loaded");
    assert!(!turn(91).0, "not at every turn");
    let (written, st) = turn(200);
    assert!(written && st.agent_waits.is_empty());
    assert_eq!(st.prompt_written, cfg.prompt);
    let own = mcp_api(&st.mcp_entry);
    assert_eq!(
        ha.lock().unwrap().subs[&ai][0]["data"]["llm_hass_api"],
        json!([own, mcp_api(&other)])
    );
    assert_eq!(told.try_iter().count(), 0);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn the_model_in_use_is_told_from_the_first_setup_on() {
    let file = tmp("model-told");
    let agent = |rows: &[Row]| rows.iter().find(|r| r.id == "agent").cloned().unwrap();
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    // The web search is in the model settings: the setup turns "recommended" off for it,
    // and the model is the one of that day.
    ha.search.insert(ai.clone(), "model");
    let mut st = State::default();
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    let told = agent(&rows);
    assert_eq!(told.key, "ha_agent_ok_model");
    assert!(told.args.contains(&("model".into(), "m-best".into())));
    let writes = ha.writes;
    let c = choices(&mut ha, &st, &body()).unwrap();
    let m = c.model.unwrap();
    assert_eq!(
        (m.now.as_str(), m.recommended.as_deref()),
        ("m-best", Some("m-best"))
    );
    assert_eq!(ha.writes, writes, "only read");
    assert!(ha.flows.is_empty() && ha.steps.is_empty());

    // Weeks later Home Assistant recommends another: chosen, the search and the tools stay.
    ha.subs.get_mut(&ai).unwrap()[0]["data"]["chat_model"] = json!("m-old");
    let c = check_all(&mut ha, &st, &body(), brain).1.unwrap();
    assert_eq!(c.current_of("model"), "m-old");
    let before = ha.subs[&ai][0]["data"].clone();
    choose_model(&mut ha, &st, model::RECOMMENDED).unwrap();
    let mut want = before;
    want["chat_model"] = json!("m-best");
    assert_eq!(ha.subs[&ai][0]["data"], want);
    assert_eq!(want["web_search"], true);
    assert!(ha.flows.is_empty() && ha.steps.is_empty());
    // No agent yet, no model.
    let c = choices(&mut ha, &State::default(), &body()).unwrap();
    assert_eq!(c.model, None);
}

#[test]
fn web_search_on_where_the_ai_has_it() {
    let file = tmp("search");
    let data = |ha: &FakeHa, ai: &str| ha.subs[ai][0]["data"].clone();
    // In the model settings (OpenAI's shape): "recommended" off, the switch on, its
    // refinements as they were.
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    ha.search.insert(ai.clone(), "model");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    let d = data(&ha, &ai);
    assert_eq!(d["web_search"], true);
    assert_eq!(d["recommended"], false);
    assert_eq!(d["web_search_user_location"], false);
    assert_eq!(d["web_search_inline_citations"], false);
    assert_eq!(d["reasoning_effort"], "low");
    assert_eq!(d["prompt"], "Sei Alfred.");
    assert!(st.web_search_done);
    assert!(
        ha.flows.is_empty() && ha.steps.is_empty(),
        "no flow left open"
    );

    // In the first form.
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    ha.search.insert(ai.clone(), "first");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    let d = data(&ha, &ai);
    assert_eq!(
        (&d["enable_google_search_tool"], &d["recommended"]),
        (&json!(true), &json!(true))
    );

    // Refused with tools attached: the agent as before.
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    ha.search.insert(ai.clone(), "refuse");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(ha.subs[&ai].len(), 1);
    let d = data(&ha, &ai);
    assert_ne!(d["enable_google_search_tool"], true);
    assert_eq!(d["llm_hass_api"], json!([format!("mcp-{}", st.mcp_entry)]));
    assert!(ha.flows.is_empty());

    // No switch anywhere: "recommended" stays on.
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(ha.subs[&ai].len(), 1);
    assert_eq!(data(&ha, &ai)["recommended"], true);

    // An agent the body made before: switched on at the next repair, once.
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    ha.search.insert(ai.clone(), "model");
    st.web_search_done = false;
    run(&mut ha, &mut st, &file, Scope::Missing);
    let d = data(&ha, &ai);
    assert_eq!(
        (&d["web_search"], &d["prompt"]),
        (&json!(true), &json!("Sei Alfred."))
    );
    assert!(st.web_search_done);
    assert!(State::load(&file).web_search_done);
    // Switched off by the user: it stays off.
    ha.subs.get_mut(&ai).unwrap()[0]["data"]["web_search"] = json!(false);
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(data(&ha, &ai)["web_search"], false);
    // Not the body's agent: never touched.
    let mut st2 = State {
        web_search_done: false,
        agent_ours: false,
        ..st.clone()
    };
    run(&mut ha, &mut st2, &file, Scope::Missing);
    assert_eq!(data(&ha, &ai)["web_search"], false);
    assert!(!st2.web_search_done);
}

#[test]
fn a_choice_made_before_the_pipeline_exists() {
    let mut ha = FakeHa::new();
    ha.add_provider("anthropic", "Claude", "claude", false);
    let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
    let file = tmp("choice-first");
    let mut st = State::default();
    let mut b = body();
    choose(&mut ha, &mut st, &mut b.choice, "ai", &openai).unwrap();
    repair(
        &mut ha,
        &mut st,
        &file,
        &b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    let p = ha.alfred();
    assert_eq!(p["stt_engine"], "stt.openai");
    assert_eq!(p["tts_engine"], "tts.openai");
    assert_eq!(p["conversation_engine"], ha.agents(&openai)[0].as_str());
    assert_eq!(st.applied_stt, "stt.openai");
    // A choice that is gone from Home Assistant: the agent's AI, as before.
    b.choice.ai = "gone".into();
    let rows = check(&mut ha, &st, &b, brain);
    assert_eq!(level(&rows, "agent").0, Level::Ok);
}

#[test]
fn home_assistants_addresses_from_its_enabled_adapters() {
    let mut ha = FakeHa::default();
    assert_eq!(ha_addresses(&mut ha), ["192.0.2.11", "fe80::1"]);
    let learned: Learned = Default::default();
    let mut st = State::default();
    assert!(learn_addresses(&mut ha, &mut st, &Some(learned.clone())));
    assert_eq!(st.ha_addresses, ["192.0.2.11", "fe80::1"]);
    assert_eq!(learned.read().unwrap().len(), 2);
    assert!(!learn_addresses(&mut ha, &mut st, &Some(learned)));
}

#[test]
fn a_fresh_home_assistant_without_ai_then_with_one() {
    let mut ha = FakeHa::new();
    let file = tmp("fresh");
    let mut st = State::default();
    let rows = check(&mut ha, &st, &body(), brain);
    assert_eq!(level(&rows, "wyoming").0, Level::Bad);
    assert_eq!(level(&rows, "ai").0, Level::Skipped);
    assert_eq!(ha.writes, 0, "a check writes nothing");

    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    for id in ["link", "wyoming", "mcp", "pipeline", "satellite", "vad"] {
        assert_eq!(level(&rows, id).0, Level::Ok, "{id}: {rows:?}");
    }
    assert_eq!(level(&rows, "agent").0, Level::Skipped);
    let p = ha
        .pipelines
        .iter()
        .find(|p| p["name"] == "Alfred")
        .unwrap()
        .clone();
    assert_eq!(p["conversation_engine"], DEFAULT_AGENT);
    assert_eq!(p["prefer_local_intents"], false);
    assert_eq!(
        (p["stt_engine"].as_str(), p["tts_voice"].as_str()),
        (Some("stt.cloud"), Some("v"))
    );
    assert_eq!(ha.current("select.alfred_assistant"), "Alfred");
    assert_eq!(ha.current("select.alfred_vad"), "relaxed");
    assert_eq!(State::load(&file), st, "saved as it went");
    assert_eq!(
        (st.satellite_before.as_str(), st.vad_before.as_str()),
        ("preferred", "default")
    );
    assert_eq!(st.satellite, "assist_satellite.alfred");
    assert_eq!(st.tools_hash, "abc");

    // The same again: nothing new.
    let writes = ha.writes;
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(ha.writes, writes);
    assert_eq!(ha.pipelines.len(), 2);

    // An AI arrives: the check says so, the repair makes the agent with the tools and the
    // pipeline follows it.
    let ai = ha.add_ai();
    let rows = check(&mut ha, &st, &body(), brain);
    assert_eq!(
        level(&rows, "agent"),
        (Level::Bad, "ha_agent_missing".into())
    );
    assert!(attention(&rows));
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(level(&rows, "agent").0, Level::Ok, "{rows:?}");
    let sub = &ha.subs[&ai][0];
    assert_eq!(
        sub["data"]["llm_hass_api"],
        json!([format!("mcp-{}", st.mcp_entry)])
    );
    assert_eq!(sub["data"]["prompt"], "Sei Alfred.");
    let p = ha.pipelines.iter().find(|p| p["name"] == "Alfred").unwrap();
    assert_eq!(p["conversation_engine"], "conversation.alfred");
    assert!(!attention(&rows));
}

/// What the notice of the restart calls the device: the name it will have.
#[test]
fn the_name_after_the_restart() {
    let dir = std::env::temp_dir().join(format!("hc-new-name-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let settings = crate::settings::Settings::in_dir(&dir);
    settings
        .save_room(&crate::settings::Room {
            id: "kitchen".into(),
            name: "Kitchen".into(),
            called: "Kitchen 2".into(),
        })
        .unwrap();
    assert_eq!(new_name("Alfred", "", &settings), "Alfred Kitchen 2");
    assert_eq!(
        new_name("Alfred Studio", "Studio", &settings),
        "Alfred Kitchen 2"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// The satellite renamed in Home Assistant: the state has its new name, and only its own.
#[test]
fn the_satellites_new_name_is_followed() {
    let mut ha = FakeHa::new();
    let file = tmp("satellite-renamed");
    let mut st = State::default();
    assert_eq!(follow_satellite(&mut ha, &mut st), Ok(false), "not set up");
    run(&mut ha, &mut st, &file, Scope::Missing);
    let lists = ha.lists;
    assert_eq!(follow_satellite(&mut ha, &mut st), Ok(false));
    assert_eq!(ha.lists, lists, "the same: the registry is not read");

    // Renamed, and another device takes the name it had.
    let rename = |ha: &mut FakeHa, to: &str| {
        for e in ha.registry.iter_mut().chain(ha.states.iter_mut()) {
            if e["entity_id"] == "assist_satellite.alfred" {
                e["entity_id"] = json!(to);
            }
        }
    };
    rename(&mut ha, "assist_satellite.study");
    ha.add_entity(
        "OTHER",
        None,
        "assist_satellite.alfred",
        "OTHER-assist_satellite",
        json!({}),
    );
    assert_eq!(follow_satellite(&mut ha, &mut st), Ok(true));
    assert_eq!(st.satellite, "assist_satellite.study");
    assert_eq!(follow_satellite(&mut ha, &mut st), Ok(false));

    // Its entry removed: another device's is never taken for it.
    ha.registry.retain(|e| e["config_entry_id"] == "OTHER");
    assert_eq!(follow_satellite(&mut ha, &mut st), Ok(false));
    assert_eq!(st.satellite, "assist_satellite.study");
}

#[test]
fn a_namesake_pipeline_becomes_a_backup_and_the_satellite_comes_back() {
    let mut ha = FakeHa::new();
    ha.add_ai();
    let file = tmp("namesake");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    // An older "Alfred" (an earlier setup), listed first: the satellite's select on
    // "Alfred" means that one.
    let mut old = ha
        .pipelines
        .iter()
        .find(|p| p["id"] == st.pipeline)
        .unwrap()
        .clone();
    old["id"] = json!("old");
    old["conversation_engine"] = json!("conversation.old");
    ha.pipelines.insert(0, old);
    ha.ws(json!({"type": "call_service", "service_data": {"entity_id": "select.alfred_assistant", "option": "Alfred"}})).unwrap();

    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    let names: Vec<String> = ha
        .pipelines
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect();
    assert!(names.contains(&"Alfred (backup)".to_string()), "{names:?}");
    assert_eq!(names.iter().filter(|n| *n == "Alfred").count(), 1);
    assert_eq!(
        ha.pipelines.iter().find(|p| p["id"] == "old").unwrap()["conversation_engine"],
        "conversation.old",
        "kept"
    );
    assert_eq!(
        ha.current("select.alfred_assistant"),
        "Alfred",
        "back on the body's"
    );
    assert_eq!(level(&rows, "satellite").0, Level::Ok, "{rows:?}");
    // Again: nothing more to do.
    let writes = ha.writes;
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(ha.writes, writes);
}

#[test]
fn the_users_choices_stay_until_their_row_is_repaired() {
    let mut ha = FakeHa::new();
    ha.add_ai();
    let file = tmp("choices");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    // The user picks another pipeline and removes the tools from the agent.
    ha.ws(json!({"type": "call_service", "service_data": {"entity_id": "select.alfred_assistant", "option": "preferred"}})).unwrap();
    let ai = st.ai_entry.clone();
    ha.subs.get_mut(&ai).unwrap()[0]["data"]["llm_hass_api"] = json!(["assist"]);
    let rows = check(&mut ha, &st, &body(), brain);
    assert_eq!(
        level(&rows, "satellite"),
        (Level::Warn, "ha_satellite_changed_preferred".into())
    );
    assert_eq!(
        level(&rows, "agent"),
        (Level::Warn, "ha_agent_no_tools".into())
    );
    assert!(rows.iter().find(|r| r.id == "satellite").unwrap().repair);

    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(ha.current("select.alfred_assistant"), "preferred", "kept");

    let rows = run(&mut ha, &mut st, &file, Scope::Row("satellite".into()));
    assert_eq!(level(&rows, "satellite").0, Level::Ok);
    let rows = run(&mut ha, &mut st, &file, Scope::Row("agent".into()));
    assert_eq!(level(&rows, "agent").0, Level::Ok);
    let apis = &ha.subs[&ai][0]["data"]["llm_hass_api"];
    assert_eq!(
        apis,
        &json!(["assist", format!("mcp-{}", st.mcp_entry)]),
        "the user's API kept"
    );
    assert_eq!(
        st.satellite_before, "preferred",
        "the first value before, not the user's later one"
    );
}

#[test]
fn unlink_removes_only_what_the_body_made() {
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let file = tmp("unlink");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert!(unlink(&mut ha, &st, "Alfred").is_empty());
    assert_eq!(ha.entries.len(), 1, "only the user's AI is left");
    assert_eq!(ha.entries[0]["entry_id"], ai.as_str());
    assert_eq!(ha.pipelines.len(), 1);
    assert!(ha.subs[&ai].is_empty());
    assert_eq!(ha.deleted_states, vec!["sensor.alfred_memory".to_string()]);
}

/// The agent deleted in Home Assistant: "Check and repair" makes it again, and "Unlink" has
/// nothing to remove there.
#[test]
fn an_agent_deleted_in_home_assistant_is_made_again() {
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let file = tmp("deleted-agent");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    let first = st.agent_sub.clone();
    let delete = |ha: &mut FakeHa, sub: &str| {
        ha.ws(
            json!({"type": "config_entries/subentries/delete", "entry_id": ai,
                         "subentry_id": sub}),
        )
        .unwrap()
    };
    delete(&mut ha, &first);
    let rows = check(&mut ha, &st, &body(), brain);
    assert_eq!(
        level(&rows, "agent"),
        (Level::Bad, "ha_agent_missing".into())
    );
    assert_eq!(level(&rows, "pipeline").0, Level::Bad, "{rows:?}");

    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert!(!attention(&rows), "{rows:?}");
    assert_eq!(level(&rows, "agent").0, Level::Ok, "{rows:?}");
    assert!(st.agent_ours && st.agent_sub != first);
    assert_eq!(ha.subs[&ai].len(), 1);
    assert_eq!(ha.subs[&ai][0]["data"]["prompt"], "Sei Alfred.");
    assert_eq!(
        ha.alfred()["conversation_engine"],
        ha.agents(&ai)[0].as_str()
    );
    assert_eq!(State::load(&file), st);

    // Deleted, and another with his name made by hand there: used, and not the body's.
    let mut by_hand = ha.subs[&ai][0].clone();
    delete(&mut ha, &st.agent_sub);
    by_hand["subentry_id"] = json!("HAND");
    ha.subs.get_mut(&ai).unwrap().push(by_hand);
    ha.add_entity(&ai, Some("HAND"), "conversation.by_hand", "HAND", json!({}));
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!((st.agent_sub.as_str(), st.agent_ours), ("HAND", false));
    assert_eq!(ha.alfred()["conversation_engine"], "conversation.by_hand");

    // Deleted, then "Unlink": no error, so nothing is kept of this setup.
    delete(&mut ha, "HAND");
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert!(st.agent_ours);
    delete(&mut ha, &st.agent_sub);
    assert_eq!(unlink(&mut ha, &st, "Alfred"), Vec::<String>::new());
}

#[test]
fn something_made_by_hand_is_used_and_left_alone() {
    let mut ha = FakeHa::new();
    // Wyoming added by hand (the satellite was discovered).
    let f = ha
        .rest(
            "POST",
            "/api/config/config_entries/flow",
            Some(json!({"handler": "wyoming"})),
        )
        .unwrap()
        .1;
    let id = f["flow_id"].as_str().unwrap().to_string();
    ha.rest(
        "POST",
        &format!("/api/config/config_entries/flow/{id}"),
        Some(json!({})),
    )
    .unwrap();
    let file = tmp("byhand");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert!(!st.wyoming_ours && st.mcp_ours);
    assert_eq!(
        ha.entries
            .iter()
            .filter(|e| e["domain"] == "wyoming")
            .count(),
        1
    );
    unlink(&mut ha, &st, "Alfred");
    assert_eq!(
        ha.entries
            .iter()
            .filter(|e| e["domain"] == "wyoming")
            .count(),
        1,
        "not ours"
    );
    assert_eq!(
        ha.current("select.alfred_assistant"),
        "preferred",
        "but put back as it was"
    );
}

// ---- the integrations of an earlier installation, or of the body before its address changed

/// Every open row's level.
fn wrong(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .filter(|r| !matches!(r.level, Level::Ok | Level::Skipped))
        .map(|r| r.key.clone())
        .collect()
}

/// Home Assistant as an earlier installation left it: its agent with its tools, its
/// pipeline, the integrations moved to `wyoming` and `mcp`. (The AI.)
fn earlier_installation(ha: &mut FakeHa, wyoming: &str, mcp: &str) -> String {
    let ai = ha.add_ai();
    run(ha, &mut State::default(), &tmp("earlier"), Scope::Missing);
    for (domain, at) in [("wyoming", wyoming), ("mcp", mcp)] {
        let id = ha.of_domain(domain)[0].clone();
        ha.points.insert(id.clone(), at.into());
        ha.start_entry(&id);
    }
    ai
}

fn agents_tools(ha: &FakeHa, ai: &str) -> Value {
    assert_eq!(ha.subs[ai].len(), 1, "one agent");
    ha.subs[ai][0]["data"]["llm_hass_api"].clone()
}

#[test]
fn installed_again_both_integrations_at_the_old_address() {
    for reconfigure in [false, true] {
        let mut ha = FakeHa::new();
        ha.reconfigure = reconfigure;
        let ai = earlier_installation(&mut ha, OLD, OLD_MCP);
        let old = (ha.of_domain("wyoming"), ha.of_domain("mcp"));
        let file = tmp("both-stale");
        let mut st = State::default();
        // The check does not call it fine, and writes nothing.
        let writes = ha.writes;
        let rows = check(&mut ha, &st, &body(), brain);
        assert_eq!(level(&rows, "wyoming").0, Level::Bad, "{rows:?}");
        assert_eq!(level(&rows, "mcp").0, Level::Bad);
        assert_eq!(level(&rows, "satellite").1, "ha_satellite_no_satellite");
        assert!(attention(&rows));
        assert_eq!(ha.writes, writes);

        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(wrong(&rows), Vec::<String>::new(), "{reconfigure}");
        assert_eq!(level(&rows, "wyoming").1, "ha_wyoming_moved");
        assert_eq!(level(&rows, "mcp").1, "ha_mcp_moved");
        // One of each, here; Wyoming's changed in place where Home Assistant can.
        let now = (ha.of_domain("wyoming"), ha.of_domain("mcp"));
        assert_eq!((now.0.len(), now.1.len()), (1, 1));
        assert_eq!(now.0 == old.0, reconfigure);
        assert_eq!(st.wyoming_ours, !reconfigure);
        assert_ne!(now.1, old.1);
        assert_eq!(ha.points[&now.0[0]], HERE);
        assert_eq!(ha.points[&now.1[0]], HERE_MCP);
        assert!(!body().presence.is_away());
        // What hangs on them: the agent's tools, the satellite's options.
        assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&now.1[0])]));
        assert_eq!(ha.current("select.alfred_assistant"), "Alfred");
        assert_eq!(ha.current("select.alfred_vad"), "relaxed");
        assert_eq!(st.satellite, "assist_satellite.alfred", "its name kept");

        // Said once; nothing more to do.
        let mut st = State::load(&file);
        let rows = check(&mut ha, &st, &body(), brain);
        assert_eq!(level(&rows, "wyoming"), (Level::Ok, "ha_wyoming_ok".into()));
        let writes = ha.writes;
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(ha.writes, writes);
    }
}

#[test]
fn only_the_tools_at_the_old_address() {
    let mut ha = FakeHa::new();
    let ai = earlier_installation(&mut ha, HERE, OLD_MCP);
    let wyoming = ha.of_domain("wyoming");
    let mut st = State::default();
    let file = tmp("mcp-stale");
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(wrong(&rows), Vec::<String>::new());
    assert_eq!(level(&rows, "mcp").1, "ha_mcp_moved");
    assert_eq!(level(&rows, "wyoming").1, "ha_wyoming_ok");
    assert_eq!(ha.of_domain("wyoming"), wyoming, "not touched");
    assert!(!st.wyoming_ours);
    assert_eq!(ha.of_domain("mcp").len(), 1);
    assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&st.mcp_entry)]));
}

#[test]
fn a_satellite_added_by_hand_with_a_name_that_no_longer_resolves() {
    for says_why in [false, true] {
        let mut ha = FakeHa::new();
        ha.says_why = says_why;
        ha.add_ai();
        let id = ha.left_behind("wyoming", HERE);
        let file = tmp("hostname");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(
            (st.wyoming_entry.as_str(), st.wyoming_ours),
            (id.as_str(), false)
        );
        ha.points.insert(id.clone(), "alfred.example:10700".into());
        ha.start_entry(&id);
        let rows = check(&mut ha, &st, &body(), brain);
        let key = if says_why { "elsewhere" } else { "not_loaded" };
        assert_eq!(
            level(&rows, "wyoming"),
            (Level::Bad, format!("ha_wyoming_{key}"))
        );
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(wrong(&rows), Vec::<String>::new());
        assert_eq!(level(&rows, "wyoming").1, "ha_wyoming_moved");
        assert_eq!(ha.points[&st.wyoming_entry], HERE);
        assert_eq!(ha.of_domain("wyoming").len(), 1);
        assert_eq!(ha.current("select.alfred_assistant"), "Alfred");
    }
}

#[test]
fn the_address_changed_while_everything_still_says_loaded() {
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let file = tmp("lease");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    for (domain, at) in [("wyoming", OLD), ("mcp", OLD_MCP)] {
        let id = ha.of_domain(domain)[0].clone();
        ha.points.insert(id, at.into());
    }
    (st.wyoming_address, st.mcp_address) = (OLD.into(), OLD_MCP.into());
    ha.connect();
    let rows = check(&mut ha, &st, &body(), brain);
    let old = rows.iter().find(|r| r.id == "wyoming").unwrap();
    assert_eq!(old.key, "ha_wyoming_elsewhere");
    assert_eq!(old.detail(|_| "{address}".into()), OLD);
    assert_eq!(level(&rows, "mcp").1, "ha_mcp_elsewhere");
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(wrong(&rows), Vec::<String>::new());
    assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&st.mcp_entry)]));
    assert_eq!(
        (ha.of_domain("wyoming").len(), ha.of_domain("mcp").len()),
        (1, 1)
    );
}

#[test]
fn loaded_is_not_connected() {
    let mut ha = FakeHa::new();
    ha.add_ai();
    let file = tmp("not-connected");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    PRESENCE.with(|p| {
        p.set(false);
        p.backdate(super::super::presence::GRACE);
    });
    let rows = check(&mut ha, &st, &body(), brain);
    assert_eq!(
        level(&rows, "wyoming"),
        (Level::Bad, "ha_wyoming_not_connected".into())
    );
    assert!(attention(&rows));
    // The integration started again connects.
    let (entry, writes) = (st.wyoming_entry.clone(), ha.writes);
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(wrong(&rows), Vec::<String>::new());
    assert_eq!((st.wyoming_entry, ha.writes), (entry, writes), "kept");
}

#[test]
fn switched_off_in_home_assistant_is_the_users() {
    let mut ha = FakeHa::new();
    let file = tmp("muted");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    let sw = ha
        .states
        .iter_mut()
        .find(|e| e["entity_id"] == "switch.alfred_mute")
        .unwrap();
    sw["state"] = json!("on");
    PRESENCE.with(|p| {
        p.set(false);
        p.backdate(super::super::presence::GRACE);
    });
    let entry = st.wyoming_entry.clone();
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(
        level(&rows, "wyoming"),
        (Level::Bad, "ha_wyoming_muted".into())
    );
    assert_eq!(level(&rows, "satellite").0, Level::Ok);
    assert_eq!(st.wyoming_entry, entry);
}

#[test]
fn another_body_with_the_same_name_keeps_its_integrations() {
    let mut ha = FakeHa::new();
    ha.other_body = Some("192.0.2.99:");
    ha.add_ai();
    let theirs = (
        ha.left_behind("wyoming", OLD),
        ha.left_behind("mcp", OLD_MCP),
    );
    let mut st = State::default();
    let rows = run(&mut ha, &mut st, &tmp("twins"), Scope::Missing);
    assert_eq!(level(&rows, "wyoming").0, Level::Ok, "{rows:?}");
    assert_eq!(ha.points[&theirs.0], OLD);
    assert_eq!(ha.points[&theirs.1], OLD_MCP);
    assert_eq!(ha.points[&st.wyoming_entry], HERE);
    assert_eq!(ha.points[&st.mcp_entry], HERE_MCP);
    assert!(st.wyoming_ours && st.mcp_ours);
    // Unlinked, only its own go.
    unlink(&mut ha, &st, "Alfred");
    assert_eq!(ha.of_domain("mcp"), [theirs.1]);
}

/// Installed again at the same address, now with its room in the name: Home Assistant has the
/// tools' entry of before under `title`, and another body's. (The two entries, the body.)
fn renamed(ha: &mut FakeHa, title: &'static str) -> (String, String, Body) {
    ha.other_body = Some("192.0.2.77:");
    ha.title = Some("Butler Bedroom");
    let theirs = ha.left_behind("mcp", "http://192.0.2.77:10701/mcp");
    ha.title = Some(title);
    let mine = ha.left_behind("mcp", HERE_MCP);
    ha.title = Some("Alfred Kitchen");
    let b = Body {
        name: "Alfred Kitchen".into(),
        ..body()
    };
    (theirs, mine, b)
}

#[test]
fn the_tools_entry_under_an_earlier_name_is_found_by_what_it_reads() {
    for title in ["Alfred", "Jarvis"] {
        for readings in [0, 1] {
            let mut ha = FakeHa::new();
            let ai = ha.add_ai();
            let (theirs, mine, b) = renamed(&mut ha, title);
            ha.readings = readings;
            let file = tmp("renamed");
            let mut st = State::default();
            let rows = repair(
                &mut ha,
                &mut st,
                &file,
                &b,
                brain,
                Scope::Missing,
                &mut |_| {},
            )
            .unwrap();
            assert_eq!(wrong(&rows), Vec::<String>::new(), "{title}");
            assert_eq!(level(&rows, "mcp").1, "ha_mcp_ok");
            assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
            assert_eq!(st.mcp_address, HERE_MCP);
            assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&mine)]));
            // The likely one first: the other body's is not even reloaded.
            assert_eq!(ha.reloads.contains(&theirs), title == "Jarvis");
            assert_eq!(ha.of_domain("mcp"), [theirs.clone(), mine.clone()]);
            // Known from now on, and left there when unlinked.
            let mut st = State::load(&file);
            ha.reloads.clear();
            let seen = read(&mut ha).unwrap();
            address::mcp(&mut ha, &seen, &mut st, &b, brain).unwrap();
            assert_eq!(ha.reloads, [mine.as_str()]);
            unlink(&mut ha, &st, &b.name);
            assert_eq!(ha.of_domain("mcp"), [theirs, mine]);
        }
    }
}

#[test]
fn a_tools_entry_that_cannot_be_told_is_the_users_to_remove() {
    for disabled in [false, true] {
        let mut ha = FakeHa::new();
        let (theirs, mine, b) = renamed(&mut ha, "Alfred");
        // The brain does not answer; or it does, and the entry is switched off.
        let says: BrainFn = if disabled { brain } else { || None };
        if disabled {
            let e = ha
                .entries
                .iter_mut()
                .find(|e| e["entry_id"] == mine.as_str());
            e.unwrap()["disabled_by"] = json!("user");
        }
        let mut st = State::default();
        let file = tmp("taken");
        let rows = repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            says,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(level(&rows, "mcp"), (Level::Bad, "ha_mcp_taken".into()));
        let row = rows.iter().find(|r| r.id == "mcp").unwrap();
        // The ones it may be: not the other body's, when it was tried.
        let names = if disabled {
            "Alfred"
        } else {
            "Alfred, Butler Bedroom"
        };
        assert_eq!(
            row.detail(|_| "{address}: {entries}".into()),
            format!("{HERE_MCP}: {names}")
        );
        assert!(attention(&rows));
        // The page opened again says the same.
        let rows = check(&mut ha, &State::load(&file), &b, brain);
        assert_eq!(level(&rows, "mcp").1, "ha_mcp_taken");
        assert!(st.mcp_entry.is_empty() && !st.mcp_ours);
        assert_eq!(ha.of_domain("mcp"), [theirs.clone(), mine.clone()]);
        assert!(!ha.reloads.contains(&mine));
        assert_eq!(ha.reloads.contains(&theirs), disabled);
        // Removed by hand, as the row says: the next run makes its own.
        ha.remove_entry(&mine);
        let rows = check(&mut ha, &State::load(&file), &b, brain);
        assert_eq!(level(&rows, "mcp").1, "ha_mcp_missing");
        let rows = repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(level(&rows, "mcp").0, Level::Ok);
        assert!(st.mcp_ours && ha.of_domain("mcp").contains(&theirs));
    }
}

fn repaired(ha: &mut FakeHa, st: &mut State, b: &Body, brain: BrainFn) -> Vec<Row> {
    repair(
        ha,
        st,
        &tmp(&b.name.replace(' ', "-")),
        b,
        brain,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap()
}

#[test]
fn a_tool_called_during_the_search_proves_nothing() {
    // Two in a row, one in each reading of the other body's entry: its server has another name.
    let mut ha = FakeHa::new();
    let (theirs, mine, b) = renamed(&mut ha, "Jarvis");
    ha.servers = Some(HashMap::from([
        (HERE_MCP, ("Alfred Kitchen", "remember")),
        (
            "http://192.0.2.77:10701/mcp",
            ("Butler Bedroom", "remember"),
        ),
    ]));
    // The likely one is the one Home Assistant read under the body's name already.
    let mut st = State::default();
    repaired(&mut ha, &mut st, &b, brain);
    assert_eq!(st.mcp_entry, mine);
    assert!(!ha.reloads.contains(&theirs));
    ha.servers.as_mut().unwrap().remove(HERE_MCP);
    ha.readings = 2;
    let named: BrainFn = || {
        Some(BrainInfo {
            name: "Alfred Kitchen".into(),
            ..brain().unwrap()
        })
    };
    let mut st = State::default();
    repaired(&mut ha, &mut st, &b, named);
    assert_eq!((&st.mcp_entry, ha.readings), (&mine, 0));
    assert!(ha.reloads.contains(&theirs));
    // Home Assistant does not tell, and the tools are read all the time: not known.
    ha.servers = None;
    let busy: BrainFn = || {
        tools_read();
        brain()
    };
    let mut st = State::default();
    let rows = repaired(&mut ha, &mut st, &b, busy);
    assert_eq!(level(&rows, "mcp").1, "ha_mcp_taken");
    assert_eq!(ha.of_domain("mcp"), [theirs, mine]);
}

#[test]
fn another_programs_tools_are_not_reloaded_by_the_search() {
    let mut ha = FakeHa::new();
    let (theirs, mine, b) = renamed(&mut ha, "Jarvis");
    ha.servers = Some(HashMap::from([(
        "http://192.0.2.77:10701/mcp",
        ("Search", "web_search"),
    )]));
    let mut st = State::default();
    repaired(&mut ha, &mut st, &b, brain);
    assert_eq!(st.mcp_entry, mine);
    assert!(!ha.reloads.contains(&theirs));
    // Nor named among the ones to remove.
    let mut st = State::default();
    let rows = repaired(&mut ha, &mut st, &b, || None);
    let row = rows.iter().find(|r| r.id == "mcp").unwrap();
    assert_eq!(row.detail(|_| "{entries}".into()), "Jarvis");
}

/// The brain counts in seconds: two readings within one are told apart.
#[test]
fn the_search_with_the_real_time() {
    REAL_TIME.with(|r| r.set(true));
    let mut ha = FakeHa::new();
    let (_, mine, b) = renamed(&mut ha, "Jarvis");
    let mut st = State::default();
    repaired(&mut ha, &mut st, &b, brain);
    assert_eq!(st.mcp_entry, mine);
}

/// The body's own entry is dead at an old address and one from before is found: the dead one
/// goes, the found one is not the body's to remove.
#[test]
fn an_entry_found_is_not_ours_even_after_one_that_was() {
    let mut ha = FakeHa::new();
    let (theirs, mine, b) = renamed(&mut ha, "Jarvis");
    let dead = ha.left_behind("mcp", OLD_MCP);
    let mut st = State {
        mcp_entry: dead,
        mcp_ours: true,
        mcp_address: OLD_MCP.into(),
        ..Default::default()
    };
    let rows = repaired(&mut ha, &mut st, &b, brain);
    assert_eq!(level(&rows, "mcp").1, "ha_mcp_moved");
    assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
    assert_eq!(ha.of_domain("mcp"), [theirs, mine]);
}

/// Another body with this one's name (no room on either) is off: its entry is not deleted
/// when this one finds its own under another name.
#[test]
fn a_namesake_that_is_off_keeps_its_entry() {
    let mut ha = FakeHa::new();
    ha.other_body = Some("192.0.2.77:");
    let theirs = ha.left_behind("mcp", "http://192.0.2.77:10701/mcp");
    ha.other_body = None;
    ha.title = Some("Jarvis");
    let mine = ha.left_behind("mcp", HERE_MCP);
    ha.title = None;
    let mut st = State::default();
    repaired(&mut ha, &mut st, &body(), brain);
    assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
    assert_eq!(ha.of_domain("mcp"), [theirs, mine]);
}

/// The tools of the agent `name`.
fn tools_of(ha: &FakeHa, ai: &str, name: &str) -> Value {
    let sub = ha.subs[ai].iter().find(|x| x["title"] == name).unwrap();
    sub["data"]["llm_hass_api"].clone()
}

/// New leases: the kitchen's body comes where the bedroom's was, that one goes elsewhere.
/// Repaired in either order, each has its own tools and only them.
#[test]
fn two_bodies_whose_addresses_moved_on() {
    for kitchen_first in [true, false] {
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let at = |name: &str, host: &str| Body {
            name: name.into(),
            host: host.into(),
            ..body()
        };
        let (mut k, mut b) = (State::default(), State::default());
        ha.other_body = Some("192.0.2.99:");
        ha.title = Some("Alfred Kitchen");
        repaired(&mut ha, &mut k, &at("Alfred Kitchen", "192.0.2.99"), brain);
        ha.title = Some("Alfred Bedroom");
        repaired(&mut ha, &mut b, &at("Alfred Bedroom", "192.0.2.7"), brain);

        // LISTED is the body's at 192.0.2.7: the kitchen's from now on.
        ha.other_body = Some("192.0.2.77:");
        let quiet: BrainFn = || {
            Some(BrainInfo {
                tools_listed_at: 1,
                ..Default::default()
            })
        };
        for kitchen in [kitchen_first, !kitchen_first] {
            if kitchen {
                ha.title = Some("Alfred Kitchen");
                repaired(&mut ha, &mut k, &at("Alfred Kitchen", "192.0.2.7"), brain);
            } else {
                ha.title = Some("Alfred Bedroom");
                repaired(&mut ha, &mut b, &at("Alfred Bedroom", "192.0.2.77"), quiet);
            }
        }
        assert_eq!(ha.points[&k.mcp_entry], HERE_MCP, "{kitchen_first}");
        assert_eq!(ha.points[&b.mcp_entry], "http://192.0.2.77:10701/mcp");
        assert_eq!(ha.of_domain("mcp").len(), 2);
        for (st, name) in [(&k, "Alfred Kitchen"), (&b, "Alfred Bedroom")] {
            assert_eq!(
                tools_of(&ha, &ai, name),
                json!([mcp_api(&st.mcp_entry)]),
                "{name}, {kitchen_first}"
            );
        }
    }
}

#[test]
fn the_tools_entry_removed_by_hand_is_made_again_and_given_to_the_agent() {
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let file = tmp("by-hand");
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    ha.remove_entry(&st.mcp_entry.clone());
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(wrong(&rows), Vec::<String>::new());
    assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&st.mcp_entry)]));
}

/// Nothing is searched where the name or the number of entries tells.
#[test]
fn the_tools_entry_by_name_or_alone_is_taken_as_before() {
    let mut ha = FakeHa::new();
    let (theirs, mine, b) = renamed(&mut ha, "Alfred");
    let none: BrainFn = || None;
    // Alone, under another name.
    ha.remove_entry(&theirs);
    let mut st = State::default();
    let seen = read(&mut ha).unwrap();
    address::mcp(&mut ha, &seen, &mut st, &b, none).unwrap();
    assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
    assert!(ha.reloads.is_empty() && st.notes.is_empty());
    // By name, among others.
    let mut ha = FakeHa::new();
    let (theirs, mine, b) = renamed(&mut ha, "Alfred Kitchen");
    let mut st = State::default();
    let seen = read(&mut ha).unwrap();
    address::mcp(&mut ha, &seen, &mut st, &b, none).unwrap();
    assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
    assert!(!ha.reloads.contains(&theirs) && st.notes.is_empty());
}

#[test]
fn a_body_home_assistant_cannot_reach_stays_red_and_says_so() {
    // Nothing there yet.
    let mut ha = FakeHa::new();
    ha.add_ai();
    ha.body_down = true;
    let file = tmp("down");
    let mut st = State::default();
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(
        level(&rows, "wyoming"),
        (Level::Bad, "ha_wyoming_refused".into())
    );
    assert_eq!(level(&rows, "mcp"), (Level::Bad, "ha_mcp_refused".into()));
    assert!(ha.of_domain("mcp").is_empty() && attention(&rows));
    // Reachable again: the next run makes everything.
    ha.body_down = false;
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(wrong(&rows), Vec::<String>::new());
    // Down again: at the right address, nothing is made or removed.
    ha.body_down = true;
    for id in ha.points.clone().keys() {
        ha.start_entry(id);
    }
    let (writes, n) = (ha.writes, ha.entries.len());
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(level(&rows, "wyoming").1, "ha_wyoming_refused");
    assert_eq!(level(&rows, "mcp").1, "ha_mcp_refused");
    assert_eq!((ha.writes, ha.entries.len()), (writes, n));
}

#[test]
fn not_an_administrator() {
    let mut ha = FakeHa::new();
    ha.admin = false;
    let file = tmp("admin");
    let mut st = State::default();
    let rows = check(&mut ha, &st, &body(), brain);
    assert_eq!(
        level(&rows, "link"),
        (Level::Bad, "ha_link_not_admin".into())
    );
    assert_eq!(
        repair(
            &mut ha,
            &mut st,
            &file,
            &body(),
            brain,
            Scope::Missing,
            &mut |_| {}
        ),
        Err("not_admin".into())
    );
    assert_eq!(ha.writes, 0);
}

#[test]
fn the_agents_instructions() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters/alfred");
    let it = agent_prompt(&dir, "it", "Alfred");
    assert!(it.starts_with("Sei Alfred"), "{it}");
    assert!(it.contains("home_control") && !it.contains("<!--"));
    assert!(agent_prompt(&dir, "xx", "Alfred").contains("Tools:"));
    // P3: the memory state of the character, and Home Assistant's people.
    for l in ["en", "it", "nl", "de"] {
        let p = agent_prompt(&dir, l, "Alfred");
        assert!(
            p.contains("{{ state_attr('sensor.alfred_memory', 'text') or '"),
            "{l}: {p}"
        );
        assert!(p.contains("{{ states.person | map(attribute='name') | join(', ') or '"));
        assert!(!p.contains('@') && !p.contains("_memoria"), "{l}");
    }
    // An instructions text of 0.2 is still recognized as the body's.
    let old = "Usa home_control.\n{{ state_attr('sensor.alfred_memoria', 'profile') or 'ancora niente' }}";
    assert!(prompt_is_ours(old, ""));
    let nl = agent_prompt(&dir, "nl", "Alfred");
    assert!(nl.starts_with("Je bent Alfred"), "{nl}");
    assert!(nl.contains("Hulpmiddelen:") && nl.contains("home_control") && !nl.contains("<!--"));
    let de = agent_prompt(&dir, "de", "Alfred");
    assert!(de.starts_with("Du bist Alfred"), "{de}");
    assert!(de.contains("Werkzeuge:") && de.contains("home_control") && !de.contains("<!--"));
}

#[test]
fn rows_say_it_in_the_language() {
    let r = Row::new("mcp", Level::Ok, "ok").arg("time", "15:02");
    assert_eq!(
        r.detail(|k| format!("[{k}] read at {{time}}")),
        "[ha_mcp_ok] read at 15:02"
    );
    assert_eq!(body().mcp_url(), "http://192.0.2.7:10701/mcp");
    let b = Body {
        host: "2001:db8::7".into(),
        ..body()
    };
    assert_eq!(b.mcp_url(), "http://[2001:db8::7]:10701/mcp");
}

#[test]
fn every_row_has_its_words() {
    let dir = locale::repo_locales();
    for lang in ["it", "en", "nl", "de"] {
        let l = locale::load(&dir, lang).unwrap();
        let src = concat!(
            include_str!("../setup.rs"),
            include_str!("check.rs"),
            include_str!("choices.rs"),
            include_str!("repair.rs"),
            include_str!("agent.rs"),
        );
        for id in ROWS {
            assert_ne!(
                l.text(&format!("ha_row_{id}")),
                format!("ha_row_{id}"),
                "{lang} ha_row_{id}"
            );
        }
        // Every Row::new("id", Level::…, "what") of the setup, the pipeline's base(…, "what")
        // and the satellite's own options.
        let mut keys: Vec<String> = Vec::new();
        for cap in src.split("Row::new(\"").skip(1) {
            let call = cap.split(')').next().unwrap();
            let parts: Vec<&str> = call.split(", ").collect();
            if let [id, lvl, what] = parts.as_slice()
                && ROWS.contains(&id.trim_end_matches('"'))
                && lvl.starts_with("Level::")
                && what.starts_with('"')
            {
                keys.push(format!(
                    "ha_{}_{}",
                    id.trim_end_matches('"'),
                    what.trim_matches('"')
                ));
            }
        }
        for cap in src.split("base(Level::").skip(1) {
            let what = cap.split('"').nth(1).unwrap();
            keys.push(format!("ha_pipeline_{what}"));
        }
        for cap in src.split("=> \"changed_").skip(1) {
            keys.push(format!(
                "ha_satellite_changed_{}",
                cap.split('"').next().unwrap()
            ));
        }
        keys.retain(|k| {
            !k.starts_with("ha_satellite_changed_d") && !k.starts_with("ha_satellite_changed_a")
        });
        keys.extend(
            [
                "ha_vad_changed_default",
                "ha_vad_changed_aggressive",
                "ha_vad_changed",
            ]
            .map(String::from),
        );
        // What a run did to an address (address.rs).
        for id in ["wyoming", "mcp"] {
            keys.extend(["moved", "refused"].map(|w| format!("ha_{id}_{w}")));
        }
        assert!(keys.len() > 30, "{keys:?}");
        for key in keys {
            assert_ne!(l.text(&key), key, "{lang}: {key}");
        }
    }
}
#[test]
fn the_openai_voice_and_transcription_are_told_the_language() {
    let mut ha = FakeHa::new();
    let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
    let sub_of = |ha: &FakeHa, e: &str| {
        ha.registry.iter().find(|x| x["entity_id"] == e).unwrap()["config_subentry_id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (tts, stt) = (sub_of(&ha, "tts.openai"), sub_of(&ha, "stt.openai"));
    let file = tmp("speech-hints");
    let mut st = State::default();
    let b = Body {
        choice: Choice {
            ai: openai.clone(),
            stt: "stt.openai".into(),
            tts: "tts.openai".into(),
            voice: String::new(),
            ..Default::default()
        },
        ..body()
    };
    let run = |ha: &mut FakeHa, st: &mut State, b: &Body| {
        repair(ha, st, &file, b, brain, Scope::Missing, &mut |_| {}).unwrap();
    };
    run(&mut ha, &mut st, &b);
    assert_eq!(ha.alfred()["tts_engine"], "tts.openai");
    let (tts_hint, stt_hint) = speech_hints("it").unwrap();
    assert_eq!(ha.speech[&tts]["prompt"], tts_hint);
    assert_eq!(
        ha.speech[&stt]["prompt"], stt_hint,
        "the English default replaced"
    );
    assert_eq!(st.tts_hint_written, tts_hint);
    // Nothing to write a second time.
    let writes = ha.writes;
    run(&mut ha, &mut st, &b);
    assert_eq!(ha.writes, writes);
    // The user's own instructions stay.
    ha.speech.get_mut(&tts).unwrap()["prompt"] = json!("Voce calma, lenta.");
    run(&mut ha, &mut st, &b);
    assert_eq!(ha.speech[&tts]["prompt"], "Voce calma, lenta.");
    // English: nothing written.
    let mut ha = FakeHa::new();
    let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
    let mut st = State::default();
    let en = Body {
        language: "en".into(),
        choice: Choice {
            ai: openai,
            stt: "stt.openai".into(),
            tts: "tts.openai".into(),
            voice: String::new(),
            ..Default::default()
        },
        ..body()
    };
    run(&mut ha, &mut st, &en);
    assert!(ha.speech.is_empty());
    assert_eq!(speech_hints("it-IT"), speech_hints("it"));
    assert_eq!(speech_hints("en"), None);
    assert_eq!(speech_hints("nl-NL"), speech_hints("nl"));
    assert!(speech_hints("nl").unwrap().1.contains("Nederlands"));
    assert_eq!(speech_hints("de-DE"), speech_hints("de"));
    assert!(speech_hints("de").unwrap().1.contains("Deutsch"));
}

#[test]
fn the_registry_keeps_enabled_entities_and_the_fields_read() {
    let v = json!([
        {"entity_id": "stt.openai", "config_entry_id": "E", "config_subentry_id": "S",
         "unique_id": "u", "platform": "openai_conversation", "disabled_by": null,
         "name": null, "original_name": "OpenAI STT", "options": {"a": 1}, "labels": []},
        {"entity_id": "sensor.unifi_port_7", "config_entry_id": "U", "platform": "unifi",
         "disabled_by": "integration"},
        {"entity_id": "light.soggiorno", "config_entry_id": "H", "platform": "hue"}
    ]);
    let r = slim_registry(v);
    assert_eq!(r.len(), 2, "the disabled one left out");
    assert_eq!(
        r[0],
        json!({"entity_id": "stt.openai", "config_entry_id": "E", "config_subentry_id": "S",
                   "unique_id": "u", "platform": "openai_conversation", "disabled_by": null})
    );
    assert_eq!(r[1]["entity_id"], "light.soggiorno");
    assert!(slim_registry(json!({"x": 1})).is_empty());
}

// ---- "only its own room" (seal.rs) ----

use seal::Gap;
use std::sync::Mutex;

fn gaps(ha: &mut FakeHa, st: &State) -> Vec<Gap> {
    let writes = ha.writes;
    let seal = check_all(ha, st, &body(), brain).2;
    assert_eq!(ha.writes, writes, "a check writes nothing");
    seal.gaps().to_vec()
}

/// Set up with an AI: the fake, its state, the AI's entry.
fn with_ai(name: &str) -> (FakeHa, State, PathBuf, String) {
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let file = tmp(name);
    let mut st = State::default();
    run(&mut ha, &mut st, &file, Scope::Missing);
    (ha, st, file, ai)
}

fn set_tools(ha: &mut FakeHa, ai: &str, tools: Value) {
    ha.subs.get_mut(ai).unwrap()[0]["data"]["llm_hass_api"] = tools;
}

fn set_pipeline(ha: &mut FakeHa, key: &str, v: Value) {
    let p = ha.pipelines.iter_mut().find(|p| p["name"] == "Alfred");
    p.unwrap()[key] = v;
}

fn put_satellite_on(ha: &mut FakeHa, option: &str) {
    ha.ws(json!({"type": "call_service", "service_data":
            {"entity_id": "select.alfred_assistant", "option": option}}))
        .unwrap();
}

#[test]
fn sealed_only_with_nothing_around_the_brain() {
    let (mut ha, st, file, ai) = with_ai("sealed");
    assert_eq!(gaps(&mut ha, &st), []);
    assert!(st.seal.is_sealed(), "a repair says it too");
    assert!(State::load(&file).seal.is_sealed(), "and keeps it");

    // The agent's tools.
    let own = format!("mcp-{}", st.mcp_entry);
    for (tools, gap) in [
        (json!(["assist", own]), Gap::OtherTools),
        (json!([own, "mcp-other"]), Gap::OtherTools),
        (json!(["assist"]), Gap::NoTools),
        (json!([]), Gap::NoTools),
        (Value::Null, Gap::NoTools),
    ] {
        set_tools(&mut ha, &ai, tools.clone());
        assert_eq!(gaps(&mut ha, &st), [gap], "{tools}");
    }
    set_tools(&mut ha, &ai, json!([own]));

    // The pipeline: Home Assistant's agent, its local commands first.
    set_pipeline(&mut ha, "conversation_engine", json!(DEFAULT_AGENT));
    assert_eq!(gaps(&mut ha, &st), [Gap::Pipeline]);
    set_pipeline(&mut ha, "conversation_engine", json!("conversation.alfred"));
    for v in [json!(true), Value::Null] {
        set_pipeline(&mut ha, "prefer_local_intents", v);
        assert_eq!(gaps(&mut ha, &st), [Gap::LocalCommands]);
    }
    set_pipeline(&mut ha, "prefer_local_intents", json!(false));

    // The satellite: on another pipeline, or on a name two pipelines have.
    put_satellite_on(&mut ha, "preferred");
    assert_eq!(gaps(&mut ha, &st), [Gap::Satellite]);
    put_satellite_on(&mut ha, "Alfred");
    let mut twin = ha.pipelines[0].clone();
    twin["id"] = json!("twin");
    twin["name"] = json!("Alfred");
    ha.pipelines.insert(0, twin);
    assert_eq!(gaps(&mut ha, &st), [Gap::Satellite]);
    ha.pipelines.remove(0);
    assert_eq!(gaps(&mut ha, &st), []);

    // Its integration, the tools' one, the AI.
    ha.body_down = true;
    for e in [st.wyoming_entry.clone(), st.mcp_entry.clone()] {
        ha.start_entry(&e);
    }
    let now = gaps(&mut ha, &st);
    assert!(
        now.contains(&Gap::Mcp) && now.contains(&Gap::NotConnected),
        "{now:?}"
    );
    ha.body_down = false;
    for e in [st.wyoming_entry.clone(), st.mcp_entry.clone()] {
        ha.start_entry(&e);
    }
    assert_eq!(gaps(&mut ha, &st), []);
    ha.remove_entry(&ai);
    assert_eq!(gaps(&mut ha, &st), [Gap::NoAi, Gap::Pipeline]);
}

/// The voice goes to the satellite that connected last: another entry of the same body.
#[test]
fn a_second_satellite_of_the_same_name_on_another_assistant() {
    let (mut ha, st, file, _) = with_ai("seal-namesake");
    let second = ha.id();
    ha.entries.push(
        json!({"entry_id": second, "domain": "wyoming", "title": "Alfred",
            "state": "loaded"}),
    );
    ha.points.insert(second.clone(), HERE.into());
    for (entity, uid, state) in [
        ("assist_satellite.alfred_2", "assist_satellite", "idle"),
        ("select.alfred_2_assistant", "pipeline", "preferred"),
    ] {
        let uid = format!("{second}-{uid}");
        ha.add_entity(&second, None, entity, &uid, json!({"state": state}));
    }
    assert_eq!(gaps(&mut ha, &st), [Gap::Namesake]);

    // With the mode on the page says why nobody answers: red, in the satellite's row.
    let key = |ha: &mut FakeHa, st: &State| level(&check(ha, st, &body(), brain), "satellite");
    assert_eq!(key(&mut ha, &st), (Level::Ok, "ha_satellite_ok".into()));
    std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
    let mut st = State::load(&file);
    let said = (Level::Bad, "seal_namesake".to_string());
    assert_eq!(key(&mut ha, &st), said);
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(
        level(&rows, "satellite"),
        said,
        "no repair helps: still said"
    );
    let _ = std::fs::remove_dir_all(file.parent().unwrap());

    let select = ha.states.last_mut().unwrap();
    select["state"] = json!("Alfred");
    assert_eq!(gaps(&mut ha, &st), []);
}

#[test]
fn without_an_ai_no_repair_seals() {
    let mut ha = FakeHa::new();
    let mut st = State::default();
    run(&mut ha, &mut st, &tmp("seal-no-ai"), Scope::Seal);
    assert_eq!(st.seal.gaps(), [Gap::NoAi, Gap::Pipeline]);
    assert_eq!(gaps(&mut ha, &st), [Gap::NoAi, Gap::Pipeline]);
}

/// The user's changes in Home Assistant: a plain repair keeps them with the mode off, undoes
/// them with it on; so does the repair before switching it on.
#[test]
fn with_only_its_room_a_repair_leaves_the_agent_the_bodys_tools_alone() {
    let (mut ha, mut st, file, ai) = with_ai("seal-repair");
    let own = format!("mcp-{}", st.mcp_entry);
    let spoil = |ha: &mut FakeHa| {
        set_tools(ha, &ai, json!(["assist", own]));
        set_pipeline(ha, "prefer_local_intents", json!(true));
        put_satellite_on(ha, "preferred");
    };
    let tools = |ha: &FakeHa| ha.subs[&ai][0]["data"]["llm_hass_api"].clone();
    let all = [Gap::OtherTools, Gap::LocalCommands, Gap::Satellite];
    spoil(&mut ha);

    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(st.seal.gaps(), all);
    assert_eq!(level(&rows, "agent").0, Level::Ok, "as before the mode");
    for row in ["agent", "pipeline", "satellite"] {
        run(&mut ha, &mut st, &file, Scope::Row(row.into()));
    }
    assert_eq!(tools(&ha), json!(["assist", own]), "the user's API kept");
    assert_eq!(st.seal.gaps(), [Gap::OtherTools]);

    spoil(&mut ha);
    run(&mut ha, &mut st, &file, Scope::Seal);
    assert_eq!(tools(&ha), json!([own]));
    assert!(st.seal.is_sealed(), "{:?}", st.seal);
    let writes = ha.writes;
    run(&mut ha, &mut st, &file, Scope::Seal);
    assert_eq!(ha.writes, writes, "nothing to do, nothing written");

    // The mode on: the row says it, and any repair puts it right.
    std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
    st = State::load(&file);
    assert!(st.room_locked);
    spoil(&mut ha);
    let rows = check(&mut ha, &st, &body(), brain);
    let agent = rows.iter().find(|r| r.id == "agent").unwrap();
    assert_eq!(agent.key, "ha_agent_more_tools");
    assert!(agent.repair);
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(tools(&ha), json!([own]));
    assert!(st.seal.is_sealed(), "{:?}", st.seal);
    assert_eq!(level(&rows, "agent").0, Level::Ok);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// With the mode on, whatever keeps the voice off is red on the page, also where the row
/// alone finds nothing wrong, or a choice of the user's.
#[test]
fn with_only_its_room_every_reason_is_a_red_row() {
    let (mut ha, _, file, ai) = with_ai("seal-rows");
    std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
    let st = State::load(&file);
    let own = json!([format!("mcp-{}", st.mcp_entry)]);
    let red = |ha: &mut FakeHa| {
        check(ha, &st, &body(), brain)
            .iter()
            .filter(|r| r.level != Level::Ok && r.id != "ai_task")
            .map(|r| (r.level, r.key.clone()))
            .collect::<Vec<_>>()
    };
    let bad = |k: &str| vec![(Level::Bad, k.to_string())];
    assert_eq!(red(&mut ha), []);
    set_tools(&mut ha, &ai, json!(["assist", own[0]]));
    assert_eq!(red(&mut ha), bad("ha_agent_more_tools"));
    set_tools(&mut ha, &ai, own);
    set_pipeline(&mut ha, "prefer_local_intents", Value::Null);
    assert_eq!(red(&mut ha), bad("seal_local_commands"));
    set_pipeline(&mut ha, "prefer_local_intents", json!(false));
    put_satellite_on(&mut ha, "preferred");
    assert_eq!(red(&mut ha), bad("ha_satellite_changed_preferred"));
    put_satellite_on(&mut ha, "Alfred");
    // Not of the voice's way: a choice as always.
    ha.ws(json!({"type": "call_service", "service_data":
            {"entity_id": "select.alfred_vad", "option": "default"}}))
        .unwrap();
    assert_eq!(
        red(&mut ha),
        [(Level::Warn, "ha_vad_changed_default".to_string())]
    );
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

// The thread, with the fake Home Assistant on a real socket.

/// The fake on this machine's network. The body it knows is at 192.0.2.7: the addresses are
/// changed on the way, both ways.
fn on_the_network(ha: Arc<Mutex<FakeHa>>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let ha = ha.clone();
            std::thread::spawn(move || serve(s.unwrap(), &ha));
        }
    });
    url
}

fn serve(mut s: std::net::TcpStream, ha: &Mutex<FakeHa>) -> Option<()> {
    use std::io::{Read, Write};
    fn more(s: &mut std::net::TcpStream, buf: &mut Vec<u8>) -> Option<()> {
        let mut c = [0u8; 4096];
        let n = s.read(&mut c).ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&c[..n]);
        Some(())
    }
    fn send(s: &mut std::net::TcpStream, v: &Value) -> Option<()> {
        let text = v.to_string().replace("192.0.2.7", "127.0.0.1");
        let mut f = vec![0x81u8, 127];
        f.extend_from_slice(&(text.len() as u64).to_be_bytes());
        f.extend_from_slice(text.as_bytes());
        s.write_all(&f).ok()
    }
    let there = |b: &[u8]| -> Value {
        let text = String::from_utf8_lossy(b).replace("127.0.0.1", "192.0.2.7");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    };
    let mut buf = Vec::new();
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        more(&mut s, &mut buf)?;
    };
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    buf.drain(..end);
    let mut first = head.split(' ');
    let (method, path) = (first.next()?, first.next()?);
    if path == "/api/websocket" {
        s.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
            .ok()?;
        send(&mut s, &json!({"type": "auth_required"}))?;
        let mut known = false;
        loop {
            let Some(f) = super::super::ws::decode_frame(&buf).ok()? else {
                more(&mut s, &mut buf)?;
                continue;
            };
            buf.drain(..f.used);
            if f.opcode != 1 {
                continue;
            }
            let v = there(&f.payload);
            if !std::mem::replace(&mut known, true) {
                send(&mut s, &json!({"type": "auth_ok"}))?;
                continue;
            }
            let id = v["id"].clone();
            let r = ha.lock().unwrap().ws(v);
            let mut out = json!({"id": id, "type": "result", "success": r.is_ok()});
            match r {
                Ok(r) => out["result"] = r,
                Err(e) => out["error"] = json!({"code": "failed", "message": e}),
            }
            send(&mut s, &out)?;
        }
    }
    let long = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "));
    let long: usize = long.map_or(0, |n| n.trim().parse().unwrap());
    while buf.len() < long {
        more(&mut s, &mut buf)?;
    }
    let body = (long > 0).then(|| there(&buf));
    let (status, v) = match ha.lock().unwrap().rest(method, path, body) {
        Ok(r) => r,
        Err(e) => (400, json!({"message": e})),
    };
    let text = v.to_string().replace("192.0.2.7", "127.0.0.1");
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n",
        text.len()
    );
    s.write_all(format!("{head}{text}").as_bytes()).ok()
}

/// With a long-lived token (not linked).
fn config_on(url: &str, file: &Path, presence: &Presence) -> SetupConfig {
    let dir = file.parent().unwrap();
    std::fs::write(dir.join("token"), "test-token").unwrap();
    SetupConfig {
        url: url.into(),
        auth: Arc::new(Auth::new(url, &dir.join("token"), dir)),
        state_file: file.into(),
        name: "Alfred".into(),
        wyoming_port: 10700,
        mcp_port: 10701,
        prompt: "Sei Alfred.".into(),
        voices: Vec::new(),
        language: "it".into(),
        brain,
        learned: None,
        presence: presence.clone(),
        settings: crate::settings::Settings::in_dir(dir),
    }
}

/// The thread as the body starts it.
fn thread_on(url: &str, file: &Path, presence: &Presence) -> Setup {
    spawn(config_on(url, file, presence), || false).unwrap()
}

/// Set up at this machine's address and sealed, and on the network.
fn sealed_on_the_network(name: &str) -> (Arc<Mutex<FakeHa>>, String, PathBuf, String) {
    let (ha, _, file, ai) = with_ai(name);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("192.0.2.7", "127.0.0.1")).unwrap();
    let ha = Arc::new(Mutex::new(ha));
    let url = on_the_network(ha.clone());
    (ha, url, file, ai)
}

const LONG: Duration = Duration::from_secs(30);

/// A real check and a real repair by the thread: the outcome to who asked, to the core, to
/// the file, and the reason to the screen.
#[test]
fn the_threads_outcome_reaches_the_core_and_the_screen() {
    let (ha, url, file, ai) = sealed_on_the_network("seal-net");
    std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
    let own = format!("mcp-{}", State::load(&file).mcp_entry);
    let presence = Presence::default();
    presence.set(true);
    let setup = thread_on(&url, &file, &presence);

    let seal = setup.check_seal().recv_timeout(LONG).unwrap();
    assert_eq!(seal.gaps(), []);
    assert!(presence.sealed());

    set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
    let _ = setup.rx.try_iter().count();
    let seal = setup.check_seal().recv_timeout(LONG).unwrap();
    assert_eq!(seal.gaps(), [Gap::OtherTools]);
    assert!(!presence.sealed());
    assert_eq!(State::load(&file).seal, seal);
    let told: Vec<_> = setup.rx.try_iter().collect();
    assert!(told.contains(&SetupEvent::Attention(true)), "{told:?}");
    assert!(
        told.iter().any(|e| matches!(e, SetupEvent::Rows(rows)
                if level(rows, "agent") == (Level::Bad, "ha_agent_more_tools".into()))),
        "{told:?}"
    );

    let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
    assert_eq!(seal.gaps(), []);
    assert!(presence.sealed());
    let tools = ha.lock().unwrap().subs[&ai][0]["data"]["llm_hass_api"].clone();
    assert_eq!(tools, json!([own]));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn the_check_of_the_day_whatever_the_date_did() {
    let t = Instant::now();
    let at = |s: u64| t + Duration::from_secs(s);
    const DAY: u64 = ByItself::DAY;
    let wall = 1_700_000_000;
    let mut b = ByItself::new(t);
    assert!(!b.is_due(0, at(59), wall));
    assert!(b.is_due(wall, at(60), wall), "at every start");
    b.first_done = true;
    // The last one was another process's.
    assert!(!b.is_due(wall - 10, at(61), wall));
    assert!(b.is_due(wall - DAY, at(61), wall));
    assert!(
        b.is_due(wall + 90 * DAY, at(61), wall),
        "the clock was ahead"
    );
    // This one's: the date went back, or did not move, or the device slept.
    b.last = Some((at(60), wall + 90 * DAY));
    assert!(!b.is_due(0, at(70), wall));
    assert!(!b.is_due(0, at(59 + DAY), wall));
    assert!(b.is_due(0, at(60 + DAY), wall));
    assert!(b.is_due(0, at(70), wall + 91 * DAY));
}

/// With a long-lived token, "sealed" is not for ever: checked at start and every day, with
/// the mode on; with it off nothing is asked of Home Assistant, as always.
#[test]
fn with_a_long_lived_token_the_voice_is_checked_every_day() {
    let (ha, url, file, ai) = sealed_on_the_network("seal-token");
    let presence = Presence::default();
    presence.set(true);
    let cfg = config_on(&url, &file, &presence);
    assert!(cfg.auth.has_token() && !cfg.auth.is_linked());
    let own = format!("mcp-{}", State::load(&file).mcp_entry);
    let (ev, told) = channel();
    // Both clocks read once: a second that ended in between would make the day's check early.
    let (t, wall) = (Instant::now(), auth::now_secs());
    let mut unsaved = Unsaved::default();
    let mut by_itself = ByItself::new(t);
    let mut turn = |s: u64| {
        let mut st = State::load(&file);
        unsaved.put_over(&mut st, &file);
        let now = (t + Duration::from_secs(s), wall + s);
        by_itself.turn(&cfg, &mut st, &mut unsaved, &ev, now);
        (State::load(&file).seal, told.try_iter().count() > 0)
    };
    let sealed = Seal::of(vec![]);
    let spoiled = Seal::of(vec![Gap::OtherTools]);

    set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
    assert_eq!(turn(61), (sealed.clone(), false), "the mode is off");
    std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
    assert_eq!(turn(62), (spoiled.clone(), true));
    assert!(!presence.sealed());

    // Put right: seen by the check after a while. Then only once a day.
    set_tools(&mut ha.lock().unwrap(), &ai, json!([own]));
    assert_eq!(turn(63), (spoiled.clone(), false));
    assert_eq!(turn(80), (sealed.clone(), true));
    assert!(presence.sealed());
    set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
    assert_eq!(turn(61 + ByItself::DAY), (sealed, false));
    assert_eq!(turn(62 + ByItself::DAY), (spoiled, true));
    assert!(!presence.sealed());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A check by itself that Home Assistant did not answer: the voice goes off, and the screen
/// says why; not a word with the mode off.
#[test]
fn a_check_by_itself_that_fails_is_said_with_the_mode_on() {
    let file = tmp("seal-silent");
    State {
        configured: true,
        seal: Seal::of(vec![]),
        ..Default::default()
    }
    .save(&file)
    .unwrap();
    let presence = Presence::default();
    let cfg = config_on("http://127.0.0.1:1", &file, &presence);
    let (ev, told) = channel();
    for locked in [false, true] {
        if locked {
            std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
        }
        let mut st = State::load(&file);
        background(&cfg, &mut st, &mut Unsaved::default(), false, &ev);
        assert!(!presence.sealed() && !State::load(&file).seal.is_sealed());
        let told: Vec<_> = told.try_iter().collect();
        assert_eq!(told.contains(&SetupEvent::Attention(true)), locked);
        let rows = told.iter().find_map(|e| match e {
            SetupEvent::Rows(r) => Some(level(r, "link").0),
            _ => None,
        });
        assert_eq!(rows, locked.then_some(Level::Bad), "{told:?}");
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A model chosen while Home Assistant does not answer was not changed, and that is said; each
/// run says what it is for.
#[test]
fn a_model_chosen_with_home_assistant_away() {
    let file = tmp("model-away");
    let setup = thread_on("http://127.0.0.1:1", &file, &Presence::default());
    let choose = SetupCmd::Choose("model".into(), "m-new".into());
    for (cmd, fails) in [(SetupCmd::Check, false), (choose, true)] {
        setup.tx.send(cmd.clone()).unwrap();
        let mut told = Vec::new();
        while told.last() != Some(&SetupEvent::Busy(false)) {
            told.push(setup.rx.recv_timeout(LONG).unwrap());
        }
        assert_eq!(told[0], SetupEvent::Started(cmd));
        let failed = told.iter().any(
            |e| matches!(e, SetupEvent::Failed(why) if why.starts_with("ha_failed_model\u{1f}")),
        );
        assert_eq!(failed, fails, "{told:?}");
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The repair before the first setup stops to ask for the room: whatever an earlier check
/// said is not its outcome.
#[test]
fn a_repair_that_asks_for_the_room_seals_nothing() {
    let mut ha = FakeHa::new();
    ha.areas = vec![json!({"area_id": "kids_room", "name": "Kids room"})];
    let file = tmp("seal-room");
    State {
        seal: Seal::of(vec![]),
        ..Default::default()
    }
    .save(&file)
    .unwrap();
    let presence = Presence::default();
    presence.set(true);
    let url = on_the_network(Arc::new(Mutex::new(ha)));
    let setup = thread_on(&url, &file, &presence);
    let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
    assert!(!seal.is_sealed());
    let told: Vec<_> = setup.rx.try_iter().collect();
    assert!(told.contains(&SetupEvent::AskRoom), "{told:?}");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The disk is full or read-only: the file still says "sealed" and is read again twice a
/// second, the last check does not.
#[test]
fn an_outcome_that_cannot_be_saved_holds_all_the_same() {
    let file = tmp("seal-unsaved");
    State {
        configured: true,
        seal: Seal::of(vec![]),
        ..Default::default()
    }
    .save(&file)
    .unwrap();
    // Where the new file is written before it takes the old one's place (root writes
    // through any permission, not through this).
    let blocked = file.with_extension("json.tmp");
    std::fs::create_dir(&blocked).unwrap();
    let presence = Presence::default();
    let setup = thread_on("http://127.0.0.1:1", &file, &presence);
    assert!(!setup.check_seal().recv_timeout(LONG).unwrap().is_sealed());
    assert!(State::load(&file).seal.is_sealed(), "not saved");
    let until = Instant::now() + Duration::from_millis(1600);
    while Instant::now() < until {
        assert!(!presence.sealed());
        std::thread::sleep(Duration::from_millis(10));
    }
    // It can be written again: the next check, with the same outcome, does.
    std::fs::remove_dir(&blocked).unwrap();
    assert!(!setup.check_seal().recv_timeout(LONG).unwrap().is_sealed());
    assert!(!State::load(&file).seal.is_sealed());
    // Another process (`home-companion ha-setup repair`) says otherwise: that one holds.
    let mut st = State::load(&file);
    st.seal = Seal::of(vec![]);
    st.save(&file).unwrap();
    let until = Instant::now() + LONG;
    while !presence.sealed() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(presence.sealed());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The thread: the last outcome is the core's from the start; a check that cannot reach Home
/// Assistant answers "not sealed", tells the core and keeps it.
#[test]
fn a_check_that_cannot_be_made_is_not_sealed() {
    let file = tmp("seal-thread");
    let dir = file.parent().unwrap().to_path_buf();
    State {
        configured: true,
        seal: Seal::of(vec![]),
        ..Default::default()
    }
    .save(&file)
    .unwrap();
    let presence = Presence::default();
    // Nobody listens there.
    let url = "http://127.0.0.1:1";
    let setup = thread_on(url, &file, &presence);
    let until = Instant::now() + Duration::from_secs(10);
    while !presence.sealed() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(presence.sealed(), "as the last check left it");
    let seal = setup.check_seal().recv_timeout(LONG).unwrap();
    assert_eq!(seal.gaps(), [Gap::Unchecked]);
    assert!(!presence.sealed());
    assert!(!State::load(&file).seal.is_sealed());
    let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
    assert!(!seal.is_sealed());
    let _ = std::fs::remove_dir_all(dir);
}

// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The setup on its thread: what the screen asks, and what it checks and repairs by itself.

use super::*;

/// What the screen asks.
#[derive(Debug, Clone, PartialEq)]
pub enum SetupCmd {
    /// Read-only (the page opened).
    Check,
    /// The first setup ("Set up") or "Check and repair".
    Repair,
    /// "Repair" on a row.
    RepairRow(String),
    /// A choice on the screen: its kind ("ai", "stt", "tts") and what was picked; then a repair.
    /// "assistant": before the first setup only kept, for it to find.
    /// "room": only the room ([`choose_room`]), no repair; "model": only the agent's model
    /// ([`model`]), then a check.
    Choose(String, String),
    /// The models the agent's form hides, for the choice open on the screen.
    Models,
    /// Remove what the body made, then the link.
    Unlink,
    /// The AI's precise use, when its integration counts it (ha/usage.rs); quiet, no "busy".
    Usage,
    /// The body's own satellite may have another name ([`follow_satellite`]); quiet too.
    Satellite,
    /// The memory was switched on or off ([`follow_tools`]): the brain has other tools; quiet too.
    Tools,
    /// Whether the voice is sealed, now ([`Setup::check_seal`]): a check, and its outcome there.
    CheckSeal(SealTo),
    /// A repair up to a sealed voice ([`Setup::repair_seal`]), and the outcome there.
    RepairSeal(SealTo),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SetupEvent {
    /// What the run that starts is for (then `Busy(true)`, and all it has to say up to
    /// `Busy(false)`).
    Started(SetupCmd),
    /// Working (true) or done (false).
    Busy(bool),
    Rows(Vec<Row>),
    /// What may be chosen on the screen, and what is in use.
    Choices(Box<Choices>),
    /// A run ended badly: the locale key of the reason, and its error.
    Failed(String),
    /// After a check by itself: something needs the user (a home card).
    Attention(bool),
    /// Nothing was done: the room comes before the first setup.
    AskRoom,
    /// The device has a new name (its room is in it), this one: the body starts again with it.
    Renamed(String),
    /// Done: what the body made is gone, the link too.
    Unlinked,
    /// The AI's precise use (None: its integration does not count it, the body estimates).
    Usage(Option<crate::usage::Precise>),
}

pub struct SetupConfig {
    pub url: String,
    pub auth: Arc<Auth>,
    pub state_file: PathBuf,
    /// The body (its address is looked up when a run starts: it may change with DHCP).
    pub name: String,
    pub wyoming_port: u16,
    pub mcp_port: u16,
    pub prompt: String,
    /// The character's preferred voices ([`Body::voices`]).
    pub voices: Vec<String>,
    /// The character's language ([`Body::language`]).
    pub language: String,
    /// The brain's status (None: it does not answer).
    pub brain: BrainFn,
    /// Home Assistant's addresses as the satellite's server lets them in.
    pub learned: Option<Learned>,
    /// Whether Home Assistant is connected to the satellite (the core tells it).
    pub presence: Presence,
    /// The body's settings: the choices made on the screen ([`Choice`]).
    pub settings: crate::settings::Settings,
}

pub struct Setup {
    pub tx: Sender<SetupCmd>,
    pub rx: Receiver<SetupEvent>,
    _thread: JoinHandle<()>,
}

impl Setup {
    /// Checks now whether the voice reaches the house only through the brain, and what is
    /// missing if not ([`seal`]). Does not wait: the outcome comes on the receiver, in some
    /// seconds; a receiver whose sender is gone = nobody can tell, so not sealed.
    pub fn check_seal(&self) -> Receiver<Seal> {
        self.ask_seal(SetupCmd::CheckSeal)
    }

    /// Repairs until the voice is sealed, whatever the user chose in Home Assistant (the
    /// agent's other tools, another pipeline), and checks: as [`Setup::check_seal`], but it may
    /// take a minute.
    pub fn repair_seal(&self) -> Receiver<Seal> {
        self.ask_seal(SetupCmd::RepairSeal)
    }

    fn ask_seal(&self, cmd: fn(SealTo) -> SetupCmd) -> Receiver<Seal> {
        let (to, outcome) = channel();
        let _ = self.tx.send(cmd(SealTo(to)));
        outcome
    }
}

#[cfg(test)]
impl Setup {
    /// Without the thread: what the screen asks, and a way to answer it.
    pub fn by_hand() -> (Setup, Receiver<SetupCmd>, Sender<SetupEvent>) {
        let (tx, cmds) = channel();
        let (events, rx) = channel();
        let s = Setup {
            tx,
            rx,
            _thread: std::thread::spawn(|| {}),
        };
        (s, cmds, events)
    }
}

/// Starts the thread: it answers the screen, and once a day (and at start, after a minute)
/// checks by itself; at start it also reloads the MCP integration when the tools changed.
pub fn spawn(cfg: SetupConfig, stop: fn() -> bool) -> io::Result<Setup> {
    let (tx, cmd_rx) = channel();
    let (ev_tx, rx) = channel();
    let h = std::thread::Builder::new()
        .name("ha-setup".into())
        .spawn(move || run(cfg, cmd_rx, ev_tx, stop))?;
    Ok(Setup { tx, rx, _thread: h })
}

fn body_of(cfg: &SetupConfig) -> Result<Body, String> {
    let ep = endpoint(&cfg.url)?;
    let host = super::super::link::local_address(&ep.host, ep.port)
        .map_err(|e| format!("{}: {e}", ep.host))?
        .to_string();
    Ok(Body {
        name: cfg.name.clone(),
        host,
        wyoming_port: cfg.wyoming_port,
        mcp_port: cfg.mcp_port,
        prompt: cfg.prompt.clone(),
        choice: cfg.settings.assistant(),
        room: cfg.settings.room().map(|r| r.id).unwrap_or_default(),
        voices: cfg.voices.clone(),
        language: cfg.language.clone(),
        presence: cfg.presence.clone(),
    })
}

pub(super) fn connect(cfg: &SetupConfig) -> Result<HaApi, String> {
    let token = cfg.auth.access_token().map_err(|e| e.to_string())?;
    HaApi::connect(&cfg.url, &token)
}

/// The choices to the screen; the pipeline's voice to the reflexes (`tts-target.json` next to
/// the state file), so they need no round trip to Home Assistant to know it.
fn send_choices(cfg: &SetupConfig, ev: &Sender<SetupEvent>, c: Choices) {
    if let Some(dir) = cfg.state_file.parent()
        && let Err(e) = super::super::tts::TtsTarget::publish(dir, c.speech.as_deref())
    {
        log::warn!(event = "ha_setup"; "{}: {e}", super::super::tts::TARGET_FILE);
    }
    let _ = ev.send(SetupEvent::Choices(Box::new(c)));
}

/// A check's outcome told to the core, and kept.
fn conclude(cfg: &SetupConfig, st: &mut State, unsaved: &mut Unsaved, seal: Seal) {
    st.set_seal(seal);
    cfg.presence.set_sealed(st.seal.is_sealed());
    unsaved.save(st, &cfg.state_file);
}

/// "Only its own room" is on and the voice is not sealed: the character does not answer, somebody
/// has to repair.
fn voice_off(st: &State) -> bool {
    st.room_locked && !st.seal.is_sealed()
}

pub(super) fn attention(rows: &[Row]) -> bool {
    rows.iter().any(|r| matches!(r.level, Level::Bad) && r.id != "ai")
        // An AI appeared and the agent is not made yet: "Complete".
        || rows.iter().any(|r| r.id == "agent" && r.key == "ha_agent_missing")
}

/// The checks the thread makes by itself.
pub(super) struct ByItself {
    started: Instant,
    /// The one at start was due (made only if there was something to check).
    pub(super) first_done: bool,
    /// The last one of the daily ones: on this process's clock, which no wrong date moves, and
    /// on the system's, which goes on while the device sleeps.
    pub(super) last: Option<(Instant, u64)>,
    again: seal::Again,
    /// The next try of what waits to be written into the agent.
    agent: seal::Again,
    /// The memory was switched on or off and Home Assistant has not read the tools since; the next
    /// try.
    pub(super) tools_late: bool,
    tools: seal::Again,
}

impl ByItself {
    /// After the start: Home Assistant may be starting too.
    const FIRST: Duration = Duration::from_secs(60);
    pub(super) const DAY: u64 = 24 * 3600;

    pub(super) fn new(started: Instant) -> ByItself {
        ByItself {
            started,
            first_done: false,
            last: None,
            again: Default::default(),
            agent: Default::default(),
            tools_late: false,
            tools: Default::default(),
        }
    }

    /// The check of the day; `checked_at` = the last one, of an earlier process too.
    pub(super) fn is_due(&self, checked_at: u64, now: Instant, wall: u64) -> bool {
        match self.last {
            _ if !self.first_done => now.duration_since(self.started) >= Self::FIRST,
            Some((at, then)) => {
                now.duration_since(at).as_secs() >= Self::DAY || wall >= then + Self::DAY
            }
            // Written with the clock ahead: nothing known.
            None => wall < checked_at || wall >= checked_at + Self::DAY,
        }
    }

    /// Nobody asked for anything: a minute after the start, then once a day; with "only its
    /// own room" on also between two ([`seal::Again`]), and with a long-lived token too, since the
    /// voice depends on it. What waits to be written into the agent is tried again meanwhile.
    pub(super) fn turn(
        &mut self,
        cfg: &SetupConfig,
        st: &mut State,
        unsaved: &mut Unsaved,
        ev: &Sender<SetupEvent>,
        (now, wall): (Instant, u64),
    ) {
        let due = self.is_due(st.checked_at, now, wall);
        let first = !self.first_done;
        self.first_done |= due;
        // Only once configured.
        if due && st.configured && cfg.auth.is_linked() {
            self.last = Some((now, wall));
            background(cfg, st, unsaved, first, ev);
            return;
        }
        if !self.first_done {
            return;
        }
        let away = cfg.presence.is_away();
        let waits = !st.agent_waits.is_empty();
        if self.agent.due(!waits, away, now) && waits && st.configured && cfg.auth.has_token() {
            try_agent_again(cfg, st);
        }
        if self.tools.due(!self.tools_late, away, now) && self.tools_late {
            self.tools_late = !tools_again(cfg, st, Duration::ZERO);
        }
        if !st.room_locked {
            return;
        }
        if !cfg.auth.has_token() {
            // Nothing can be checked any more.
            conclude(cfg, st, unsaved, Seal::default());
        } else if self.again.due(st.seal.is_sealed(), away, now) || due {
            if due {
                self.last = Some((now, wall));
            }
            check_again(cfg, st, unsaved, ev);
        }
    }
}

pub(super) fn run(
    cfg: SetupConfig,
    cmds: Receiver<SetupCmd>,
    ev: Sender<SetupEvent>,
    stop: fn() -> bool,
) {
    let mut by_itself = ByItself::new(Instant::now());
    let mut usage = super::super::usage::Tracker::default();
    let mut unsaved = Unsaved::default();
    loop {
        if stop() {
            return;
        }
        let cmd = match cmds.recv_timeout(Duration::from_millis(500)) {
            Ok(c) => Some(c),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => return,
        };
        let mut st = State::load(&cfg.state_file);
        unsaved.put_over(&mut st, &cfg.state_file);
        // At start, and after `home-companion ha-setup` in another process.
        cfg.presence.set_sealed(st.seal.is_sealed());
        let Some(cmd) = cmd else {
            let now = (Instant::now(), auth::now_secs());
            by_itself.turn(&cfg, &mut st, &mut unsaved, &ev, now);
            continue;
        };
        if cmd == SetupCmd::Usage {
            usage_run(&cfg, &st, &mut usage, &ev);
            continue;
        }
        if cmd == SetupCmd::Satellite {
            if st.configured && cfg.auth.is_linked() {
                match connect(&cfg).and_then(|mut api| follow_satellite(&mut api, &mut st)) {
                    Ok(true) => {
                        if let Err(e) = st.save(&cfg.state_file) {
                            log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
                        }
                    }
                    Ok(false) => {}
                    Err(e) => log::info!(event = "ha_setup"; "the satellite's name: {e}"),
                }
            }
            continue;
        }
        if cmd == SetupCmd::Tools {
            // The switch goes to the brain at once (brain_link::feed_ha_token).
            by_itself.tools_late = !tools_again(&cfg, &mut st, Duration::from_secs(3));
            continue;
        }
        let _ = ev.send(SetupEvent::Started(cmd.clone()));
        if ev.send(SetupEvent::Busy(true)).is_err() {
            return;
        }
        let brain = cfg.brain;
        let t0 = Instant::now();
        let mut restarting = false;
        // False: it stopped before looking at anything.
        let mut looked = true;
        let result = (|| -> Result<(), String> {
            let mut body = body_of(&cfg)?;
            // Chosen after an earlier setup, since unlinked: not in the name, asked again.
            if !st.configured && cfg.settings.room().is_some_and(|r| r.called.is_empty()) {
                body.room.clear();
            }
            let mut api = match connect(&cfg) {
                Ok(api) => api,
                // Said on the page, in its first row; nothing else is known.
                Err(e) if cmd != SetupCmd::Unlink && e != "not_admin" => {
                    log::warn!(event = "ha_setup"; "{cmd:?}: {e}");
                    conclude(&cfg, &mut st, &mut unsaved, Seal::default());
                    if matches!(&cmd, SetupCmd::Choose(kind, _) if kind == "model") {
                        let _ = ev.send(SetupEvent::Failed(format!("ha_failed_model\u{1f}{e}")));
                    }
                    let _ = ev.send(SetupEvent::Rows(unreachable_rows(e)));
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            if cmd != SetupCmd::Unlink && learn_addresses(&mut api, &mut st, &cfg.learned) {
                let _ = st.save(&cfg.state_file);
            }
            match &cmd {
                SetupCmd::Choose(kind, id) if kind == "model" => {
                    if let Err(e) = choose_model(&mut api, &st, id) {
                        log::warn!(event = "ha_setup"; "model {id}: {} {}", e.key, e.why);
                        let _ = ev.send(SetupEvent::Failed(format!("{}\u{1f}{}", e.key, e.why)));
                    }
                    check_and_tell(&cfg, &mut api, &mut st, &mut unsaved, &body, &ev);
                }
                SetupCmd::Choose(kind, id) if kind == "room" => {
                    let before = cfg.settings.room().unwrap_or_default().called;
                    let renamed = choose_room(&mut api, &mut st, &mut body, &cfg.settings, id)?;
                    let _ = st.save(&cfg.state_file);
                    restarting = renamed;
                    let _ = ev.send(if renamed {
                        SetupEvent::Renamed(new_name(&body.name, &before, &cfg.settings))
                    } else {
                        SetupEvent::Choices(Box::new(choices(&mut api, &st, &body)?))
                    });
                }
                SetupCmd::Choose(kind, id)
                    if kind == "assistant" && (st.room_locked || !st.configured) =>
                {
                    if st.room_locked {
                        log::warn!(event = "ha_setup"; "only its own room: no other assistant");
                    } else {
                        choose(&mut api, &mut st, &mut body.choice, kind, id)?;
                        cfg.settings.save_assistant(&body.choice);
                        let _ = st.save(&cfg.state_file);
                    }
                    send_choices(&cfg, &ev, choices(&mut api, &st, &body)?);
                }
                SetupCmd::Models => match choices_asked(&mut api, &st, &body, true) {
                    Ok(c) => send_choices(&cfg, &ev, c),
                    Err(e) => log::warn!(event = "ha_setup"; "models: {e}"),
                },
                SetupCmd::Check | SetupCmd::CheckSeal(_) => {
                    let (rows, choices, seal) = check_all(&mut api, &st, &body, brain);
                    conclude(&cfg, &mut st, &mut unsaved, seal);
                    let _ = ev.send(SetupEvent::Attention(
                        st.configured && (attention(&rows) || voice_off(&st)),
                    ));
                    let _ = ev.send(SetupEvent::Rows(rows));
                    if let Some(c) = choices {
                        send_choices(&cfg, &ev, c);
                    }
                }
                SetupCmd::Repair
                | SetupCmd::RepairRow(_)
                | SetupCmd::RepairSeal(_)
                | SetupCmd::Choose(..) => {
                    if let SetupCmd::Choose(kind, id) = &cmd {
                        choose(&mut api, &mut st, &mut body.choice, kind, id)?;
                        cfg.settings.save_assistant(&body.choice);
                        let _ = st.save(&cfg.state_file);
                        log::info!(event = "ha_setup"; "chosen on the screen: {kind} {id}");
                    }
                    if room_wanted(&mut api, &st, &cfg.settings) {
                        let c = choices(&mut api, &st, &body)?;
                        send_choices(&cfg, &ev, c);
                        let _ = ev.send(SetupEvent::AskRoom);
                        looked = false;
                        return Ok(());
                    }
                    let scope = match &cmd {
                        SetupCmd::RepairRow(id) => Scope::Row(id.clone()),
                        SetupCmd::RepairSeal(_) => Scope::Seal,
                        _ => Scope::Missing,
                    };
                    if other::back_to_own(&mut st, &mut body.choice, &scope) {
                        cfg.settings.save_assistant(&body.choice);
                        let _ = st.save(&cfg.state_file);
                        log::info!(event = "ha_setup"; "only its own room: back to the body's assistant");
                    }
                    let ev2 = ev.clone();
                    let mut progress = move |rows: &[Row]| {
                        let _ = ev2.send(SetupEvent::Rows(rows.to_vec()));
                    };
                    let rows = repair(
                        &mut api,
                        &mut st,
                        &cfg.state_file,
                        &body,
                        brain,
                        scope,
                        &mut progress,
                    )?;
                    let seal = st.seal.clone();
                    conclude(&cfg, &mut st, &mut unsaved, seal);
                    let not_ok: Vec<&str> = rows
                        .iter()
                        .filter(|r| !matches!(r.level, Level::Ok | Level::Skipped))
                        .map(|r| r.id.as_str())
                        .collect();
                    log::info!(
                        event = "ha_setup", ms = t0.elapsed().as_millis() as u64;
                        "{cmd:?} done in {} ms: {}",
                        t0.elapsed().as_millis(),
                        if not_ok.is_empty() { "all fine".to_string() } else { format!("still to fix: {}", not_ok.join(", ")) }
                    );
                    let _ = ev.send(SetupEvent::Attention(attention(&rows) || voice_off(&st)));
                    if let Ok(c) = choices(&mut api, &st, &body) {
                        send_choices(&cfg, &ev, c);
                    }
                }
                // Answered above, without "busy".
                SetupCmd::Usage | SetupCmd::Satellite | SetupCmd::Tools => {}
                SetupCmd::Unlink => {
                    // The satellite goes back to the assistant it had before.
                    conclude(&cfg, &mut st, &mut unsaved, Seal::default());
                    let errors = unlink(&mut api, &st, &body.name);
                    if errors.is_empty() {
                        let _ = std::fs::remove_file(&cfg.state_file);
                    }
                    drop(api);
                    if let Some(dir) = cfg.state_file.parent() {
                        let _ = super::super::tts::TtsTarget::publish(dir, None);
                    }
                    cfg.settings.forget_assistant();
                    cfg.auth.unlink();
                    let _ = ev.send(SetupEvent::Unlinked);
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            log::warn!(event = "ha_setup"; "{cmd:?}: {e}");
            // Stopped half way: whatever it left is not known.
            conclude(&cfg, &mut st, &mut unsaved, Seal::default());
            let key = if e == "not_admin" {
                "ha_failed_admin"
            } else {
                "ha_failed"
            };
            let _ = ev.send(SetupEvent::Failed(format!("{key}\u{1f}{e}")));
            if cmd == SetupCmd::Unlink {
                // Home Assistant away: the link goes anyway (what was made stays, listed in
                // the log), so the user is never stuck. The tools' entry stays too, so an
                // assistant that has them still works.
                if st.tools_given.iter().any(|g| !g.api.is_empty()) {
                    log::warn!(event = "ha_setup"; "unlink: an assistant of the user's keeps the body's tools");
                }
                cfg.settings.forget_assistant();
                cfg.auth.unlink();
                let _ = ev.send(SetupEvent::Unlinked);
            }
        }
        if let SetupCmd::CheckSeal(to) | SetupCmd::RepairSeal(to) = &cmd {
            let _ = to.0.send(if looked {
                st.seal.clone()
            } else {
                Seal::default()
            });
        }
        // The name this thread knows is the old one: nothing more until the body starts again.
        if restarting {
            return;
        }
        if ev.send(SetupEvent::Busy(false)).is_err() {
            return;
        }
    }
}

/// The AI's precise use to the screen; nothing sent when Home Assistant does not answer (the
/// screen keeps what it has).
fn usage_run(
    cfg: &SetupConfig,
    st: &State,
    tracker: &mut super::super::usage::Tracker,
    ev: &Sender<SetupEvent>,
) {
    if !cfg.auth.is_linked() || st.ai_entry.is_empty() {
        let _ = ev.send(SetupEvent::Usage(None));
        return;
    }
    let r = connect(cfg)
        .and_then(|mut api| tracker.refresh(&mut api, &st.ai_entry, auth::now_secs() as i64));
    match r {
        Ok(p) => {
            let _ = ev.send(SetupEvent::Usage(p));
        }
        Err(e) => log::info!(event = "usage"; "precise use: {e}"),
    }
}

/// A check by itself: its outcome to the core, its rows and choices to the screen.
fn check_and_tell(
    cfg: &SetupConfig,
    api: &mut dyn Api,
    st: &mut State,
    unsaved: &mut Unsaved,
    body: &Body,
    ev: &Sender<SetupEvent>,
) {
    let (rows, choices, seal) = check_all(api, st, body, cfg.brain);
    conclude(cfg, st, unsaved, seal);
    let _ = ev.send(SetupEvent::Attention(attention(&rows) || voice_off(st)));
    let _ = ev.send(SetupEvent::Rows(rows));
    if let Some(c) = choices {
        send_choices(cfg, ev, c);
    }
}

/// A check by itself that could not be made; with "only its own room" on it keeps the voice off, so
/// the screen says it.
fn not_checked(
    cfg: &SetupConfig,
    st: &mut State,
    unsaved: &mut Unsaved,
    ev: &Sender<SetupEvent>,
    error: String,
) {
    log::info!(event = "ha_setup"; "check: {error}");
    conclude(cfg, st, unsaved, Seal::default());
    if st.room_locked {
        let _ = ev.send(SetupEvent::Attention(true));
        let _ = ev.send(SetupEvent::Rows(unreachable_rows(error)));
    }
}

/// With "only its own room" on, a check that changes nothing in Home Assistant ([`ByItself`]).
fn check_again(cfg: &SetupConfig, st: &mut State, unsaved: &mut Unsaved, ev: &Sender<SetupEvent>) {
    match body_of(cfg).and_then(|b| connect(cfg).map(|api| (api, b))) {
        Ok((mut api, body)) => check_and_tell(cfg, &mut api, st, unsaved, &body, ev),
        Err(e) => not_checked(cfg, st, unsaved, ev, e),
    }
}

/// What the brain says once it has the memory as the settings do; after `most` whatever it says.
pub(super) fn brain_with_memory(brain: BrainFn, on: bool, most: Duration) -> Option<BrainInfo> {
    let until = Instant::now() + most;
    loop {
        let info = brain();
        if info.as_ref().is_some_and(|b| b.memory == on) || Instant::now() >= until {
            return info;
        }
        std::thread::sleep(Duration::from_millis(200).min(most));
    }
}

/// After the memory's switch: Home Assistant reads the tools again once the brain has changed them
/// (waited for at most `most`). False: still to be done.
fn tools_again(cfg: &SetupConfig, st: &mut State, most: Duration) -> bool {
    if !st.configured || !cfg.auth.is_linked() || st.mcp_entry.is_empty() {
        return true;
    }
    let Some(on) = cfg.settings.for_the_brain().0 else {
        return true;
    };
    let info = brain_with_memory(cfg.brain, on, most);
    if info.as_ref().is_none_or(|b| b.memory != on) {
        return false;
    }
    match connect(cfg).and_then(|mut api| follow_tools(&mut api, st, &info)) {
        Ok(changed) => {
            if changed && let Err(e) = st.save(&cfg.state_file) {
                log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
            }
            true
        }
        Err(e) => {
            log::info!(event = "ha_setup"; "the tools: {e}");
            false
        }
    }
}

/// The brain's tools are not the ones Home Assistant last read: it reads them again. True: `st`
/// changed.
pub(super) fn follow_tools(
    api: &mut dyn Api,
    st: &mut State,
    brain: &Option<BrainInfo>,
) -> Result<bool, String> {
    let Some(b) = brain else {
        return Ok(false);
    };
    if b.tools_hash.is_empty() || b.tools_hash == st.tools_hash || st.mcp_entry.is_empty() {
        return Ok(false);
    }
    api.rest(
        "POST",
        &format!("/api/config/config_entries/entry/{}/reload", st.mcp_entry),
        None,
    )?;
    st.tools_hash = b.tools_hash.clone();
    log::info!(event = "ha_setup"; "the tools changed: Home Assistant reads them again");
    Ok(true)
}

/// The check by itself: at start the tools are read again if they changed; then the rows.
pub(super) fn background(
    cfg: &SetupConfig,
    st: &mut State,
    unsaved: &mut Unsaved,
    at_start: bool,
    ev: &Sender<SetupEvent>,
) {
    let brain = (cfg.brain)();
    let r = (|| -> Result<(), String> {
        let body = body_of(cfg)?;
        let mut api = connect(cfg)?;
        learn_addresses(&mut api, st, &cfg.learned);
        if at_start {
            follow_tools(&mut api, st, &brain)?;
        }
        if at_start && !body.other() {
            match refresh_prompt(&mut api, st, &body) {
                Ok(Step::Waits(server)) => st.wait_for(server),
                Ok(_) => {}
                Err(e) => log::warn!(event = "ha_setup"; "agent instructions: {e}"),
            }
        }
        if at_start && !st.pipeline.is_empty() && !body.other() {
            match read(&mut api).and_then(|seen| refresh_speech(&mut api, &seen, st, &body)) {
                Ok(true) => {
                    if let Err(e) = st.save(&cfg.state_file) {
                        log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
                    }
                }
                Ok(false) => {}
                Err(e) => log::warn!(event = "ha_setup"; "language of the voice: {e}"),
            }
        }
        check_and_tell(cfg, &mut api, st, unsaved, &body, ev);
        Ok(())
    })();
    if let Err(e) = r {
        not_checked(cfg, st, unsaved, ev, e);
    }
    st.checked_at = auth::now_secs();
    if let Err(e) = st.save(&cfg.state_file) {
        log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
    }
}

/// What waited for an MCP server ([`State::agent_waits`]), tried again. Quiet: nothing is wrong
/// with the agent, it is only as it was.
fn try_agent_again(cfg: &SetupConfig, st: &mut State) {
    let save = |st: &State| {
        if let Err(e) = st.save(&cfg.state_file) {
            log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
        }
    };
    let r = body_of(cfg).and_then(|body| {
        let mut api = connect(cfg)?;
        let seen = read(&mut api)?;
        let waits = other::settle(&mut api, &seen, st, &body, false, &save)?;
        if body.other() {
            // Nothing else is written: what still waits is kept as it is, and not said again.
            if waits.is_none() {
                st.agent_waits.clear();
            }
        } else if agent_of(&seen, st, &body).is_none() {
            // Gone meanwhile: a repair makes another, up to date.
            st.agent_waits.clear();
        } else {
            agent_to_date(&mut api, &seen, st, &body, &save)?;
        }
        if let Some(server) = waits {
            st.wait_for(server);
        }
        save(st);
        Ok(())
    });
    if let Err(e) = r {
        log::info!(event = "ha_setup"; "agent, still to be written: {e}");
    }
}

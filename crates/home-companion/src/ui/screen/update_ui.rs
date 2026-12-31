// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The update as the screen tells it: what there is, its steps, the restart, how it went.

use super::*;

impl<S: Screen> Ui<S> {
    /// The updates by touch.
    pub(super) fn wire_updates(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_update_check(move || {
            if let Some(ui) = ui.upgrade() {
                if let Some(u) = &ui.updater {
                    u.check_now();
                }
                ui.refresh_update();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_update_prerelease(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::UpdatePrerelease(on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_update_install(move || {
            if let Some(ui) = ui.upgrade() {
                ui.update_install();
            }
        });
    }

    /// Settings → Info: what the check found and what the update service says.
    pub(super) fn refresh_update(&self) {
        // The demo's sample stays (`--state update`).
        if self.opts.demo.is_some() {
            return;
        }
        let v = self.update_view();
        self.screen.set_update(&v);
        self.screen.set_update_held(self.update_to_watch());
    }

    fn update_view(&self) -> UpdateView {
        let l = self.locale.borrow();
        let current = env!("CARGO_PKG_VERSION");
        let Some(u) = &self.updater else {
            return UpdateView {
                facts: l.text("update_facts_off").replace("{v}", current),
                state: l.text("update_off").into(),
                progress: -1.0,
                ..Default::default()
            };
        };
        let st = u.state();
        let now = now_unix() as i64;
        let checked = match st.checked_at {
            Some(t) => {
                let (hm, day) = local_hm(t);
                if day == local_hm(now).1 {
                    l.text("update_today").replace("{t}", &hm)
                } else {
                    format!("{} {hm}", short_date(&l, t))
                }
            }
            None => l.text("update_never").into(),
        };
        let dir = self.opts.state_dir.clone();
        let service = dir.as_deref().and_then(crate::update::status);
        let requested = dir.as_deref().is_some_and(crate::update::requested);
        // What the service said in the last hour (a "done" stays a day).
        let recent = service.filter(|s| {
            let age = now - s.at;
            age < if s.phase == "done" { 86_400 } else { 3_600 }
        });
        let working = |s: &crate::update::Status| {
            matches!(
                s.phase.as_str(),
                "downloading" | "checking" | "installing" | "waiting"
            )
        };
        let busy = requested || recent.as_ref().is_some_and(working);
        // An install under way, or just over (ten minutes): its steps.
        let shown_steps = if requested {
            Some(None)
        } else {
            recent
                .as_ref()
                .filter(|s| now - s.at < 600 || working(s))
                .filter(|s| {
                    working(s) || matches!(s.phase.as_str(), "done" | "failed" | "rolled-back")
                })
                .map(Some)
        };
        let target = recent
            .as_ref()
            .map(|s| s.version.clone())
            .filter(|v| !v.is_empty())
            .or_else(|| st.latest.as_ref().map(|r| r.version.clone()))
            .unwrap_or_default();
        let (steps, progress) = match shown_steps {
            Some(s) => self.update_steps(&l, s, &target),
            None => (Vec::new(), -1.0),
        };
        let (state, attention) = match &recent {
            _ if requested => (l.text("update_progress").replace("{v}", &target), false),
            Some(s) if working(s) => (l.text("update_progress").replace("{v}", &s.version), false),
            // The service's reason is for the log (English, technical); the screen says what happened.
            Some(s) if s.phase == "failed" => (l.text("update_failed").into(), true),
            Some(s) if s.phase == "rolled-back" => (l.text("update_rolled_back").into(), true),
            Some(s) if s.phase == "done" && s.version == current => {
                (l.text("update_done").replace("{v}", current), false)
            }
            _ if st.checking => (l.text("update_checking").into(), false),
            _ if st.failed => (l.text("update_check_failed").into(), true),
            _ => match &st.latest {
                Some(r) if r.sha256.is_empty() => {
                    (l.text("update_no_sha").replace("{v}", &r.version), true)
                }
                Some(r) => (l.text("update_available").replace("{v}", &r.version), true),
                None if st.checked_at.is_some() => (l.text("update_none").into(), false),
                None => (String::new(), false),
            },
        };
        // Offered only with the hash to show (and to check against).
        let install = match &st.latest {
            Some(r) if !busy && !r.sha256.is_empty() => {
                l.text("update_install").replace("{v}", &r.version)
            }
            _ => String::new(),
        };
        let offered = st.latest.as_ref().filter(|_| !busy);
        let question = offered
            .map(|r| l.text("update_question").replace("{v}", &r.version))
            .unwrap_or_default();
        let facts = l
            .text("update_facts")
            .replace("{v}", current)
            .replace("{repo}", &u.repo)
            .replace("{when}", &checked);
        UpdateView {
            facts,
            state,
            notes: offered.map(|r| r.notes.clone()).unwrap_or_default(),
            sha: offered
                .filter(|r| !r.sha256.is_empty())
                .map(|r| crate::update::sha_groups(&r.sha256))
                .unwrap_or_default(),
            attention,
            install,
            busy,
            question,
            confirm: l.text("update_confirm").into(),
            steps,
            progress,
            prerelease: Some(u.prerelease()),
        }
    }

    /// The five steps of an install for the page, and the download's progress (-1: none).
    pub(super) fn update_steps(
        &self,
        l: &Locale,
        s: Option<&crate::update::Status>,
        version: &str,
    ) -> (Vec<super::super::UpdateStepView>, f32) {
        use crate::update::StepState;
        let states = crate::update::steps(s);
        let mb = |b: u64| {
            format!("{:.1}", b as f64 / 1_000_000.0).replace('.', l.text("decimal_separator"))
        };
        let mut progress = -1.0;
        let rows = crate::update::STEPS
            .iter()
            .zip(states)
            .map(|(step, state)| {
                let label = match *step {
                    "downloading" => l.text("update_step_download").replace("{v}", version),
                    "checking" => l.text("update_step_check").to_string(),
                    "installing" => l.text("update_step_install").to_string(),
                    "waiting" => l.text("update_step_verify").to_string(),
                    _ => l.text("update_step_done").replace("{v}", version),
                };
                let detail = match (*step, state, s) {
                    ("downloading", StepState::Now, None) => {
                        l.text("update_step_starting").to_string()
                    }
                    ("downloading", StepState::Now, Some(st)) if st.total > 0 => {
                        progress = (st.bytes as f32 / st.total as f32).clamp(0.0, 1.0);
                        l.text("update_mb_of")
                            .replace("{a}", &mb(st.bytes))
                            .replace("{b}", &mb(st.total))
                    }
                    ("downloading", StepState::Now, Some(st)) => {
                        l.text("update_mb").replace("{a}", &mb(st.bytes))
                    }
                    ("installing", StepState::Now, _) => {
                        l.text("update_step_install_detail").to_string()
                    }
                    // A service before 0.3.0 does not say how long is left.
                    ("waiting", StepState::Now, Some(st)) if st.left > 0 => l
                        .text("update_step_verify_left")
                        .replace("{s}", &st.left.to_string()),
                    _ => String::new(),
                };
                super::super::UpdateStepView {
                    label,
                    detail,
                    state: match state {
                        StepState::Done => "done",
                        StepState::Now => "now",
                        StepState::Todo => "todo",
                        StepState::Failed => "failed",
                    },
                }
            })
            .collect();
        (rows, progress)
    }

    /// An install asked or under way (the Updates page does not go home by itself then).
    pub(super) fn update_going(&self) -> bool {
        let Some(dir) = self.opts.state_dir.as_deref() else {
            return false;
        };
        crate::update::requested(dir)
            || crate::update::status(dir).is_some_and(|s| {
                matches!(
                    s.phase.as_str(),
                    "downloading" | "checking" | "installing" | "waiting"
                ) && now_unix() as i64 - s.at < 3_600
            })
    }

    /// The body started again in the middle of an install: its page, to see the end. Nobody touched
    /// anything: with the pages behind the PIN it is [`UPDATING`], and no pad.
    pub(super) fn back_after_update(self: &Rc<Self>) {
        if !self.update_to_watch() {
            return;
        }
        let page = if self.page_allowed("update") {
            "update"
        } else {
            UPDATING
        };
        log::info!(event = "update", page; "update: back after the restart, its page");
        self.screen.set_page(page);
        self.on_page(page);
    }

    /// The new version is being put in or checked: [`UPDATING`] has something to show, and the
    /// Updates page has no way out by touch.
    pub(super) fn update_to_watch(&self) -> bool {
        let dir = self.opts.state_dir.as_deref();
        let status = dir.and_then(crate::update::status);
        status.is_some_and(|s| crate::update::under_way(&s, now_unix() as i64))
    }

    /// The page on screen is the one of an install under way: no touch, key or remote leaves it.
    /// The voice, the intercom and whatever comes over it do as ever.
    pub(super) fn update_holds(&self) -> bool {
        matches!(self.screen.get_page().as_str(), "update" | UPDATING) && self.update_to_watch()
    }

    /// Leaving a mirrored phone's page, the one of an install under way that it covers: its Home
    /// button goes back there, not past it.
    pub(super) fn update_under_mirror(&self) -> Option<&'static str> {
        if self.room_lock.borrow().page_seen != super::super::mirror::PAGE {
            return None;
        }
        let back = match self.desk.borrow().mirror_back.as_str() {
            "update" => "update",
            UPDATING => UPDATING,
            _ => return None,
        };
        self.update_to_watch().then_some(back)
    }

    /// [`UPDATING`] open, and every second after: what the install does; once it is over how it
    /// ended, on the home.
    pub(super) fn watch_update(self: &Rc<Self>) {
        if self.opts.demo.is_some() {
            return;
        }
        if self.update_to_watch() {
            self.refresh_update();
            return;
        }
        self.screen.set_page("home");
        self.on_page("home");
        self.update_result_check();
    }

    /// The installer is about to restart the body: the notice, on whatever page (the Updates
    /// page may have been left minutes ago). Looked for more often while it installs.
    pub(super) fn update_restart_check(&self, s: &crate::update::Status, now: i64) {
        let installing = s.phase == "installing" && now - s.at < 600;
        let every = if installing {
            UPDATE_WATCH_INSTALLING
        } else {
            UPDATE_WATCH
        };
        if self.update_watch.interval() != every {
            self.update_watch.set_interval(every);
        }
        let up = self.restart.borrow().as_ref().map(|n| n.why.ours());
        if let (None, Some(left)) = (up, crate::update::restart_in(s, now)) {
            self.restart_soon(Why::Update(s.version.clone()), left);
        } else if up == Some(false) && !installing {
            // It failed instead: how, in its own dialog.
            self.restart_off();
        }
    }

    /// How the last install ended, if it is recent and not acknowledged yet: a dialog with OK.
    pub(super) fn update_result_check(&self) {
        let Some(dir) = self.opts.state_dir.as_deref() else {
            return;
        };
        let Some(s) = crate::update::status(dir) else {
            return;
        };
        self.update_restart_check(&s, now_unix() as i64);
        if !matches!(s.phase.as_str(), "done" | "failed" | "rolled-back")
            || now_unix() as i64 - s.at > 86_400
        {
            return;
        }
        let key = format!("{} {} {}", s.phase, s.version, s.at);
        let seen =
            std::fs::read_to_string(crate::update::dir(dir).join("seen")).unwrap_or_default();
        if seen.trim() == key || *self.update_result_shown.borrow() == key {
            return;
        }
        if !self.screen.get_dialog().is_empty() {
            return;
        }
        let l = self.locale.borrow();
        let current = env!("CARGO_PKG_VERSION");
        if s.phase == "done" {
            let now = Instant::now();
            self.satisfied.set(Some((now, now + SATISFIED_FOR)));
        }
        let (title, text, ok) = match s.phase.as_str() {
            "done" => (
                l.text("update_result_done_title").to_string(),
                l.text("update_result_done_text").replace("{v}", current),
                true,
            ),
            "rolled-back" => (
                l.text("update_result_failed_title").to_string(),
                l.text("update_result_rolled_text")
                    .replace("{new}", &s.version)
                    .replace("{v}", current),
                false,
            ),
            _ => (
                l.text("update_result_failed_title").to_string(),
                l.text("update_result_failed_text").replace("{v}", current),
                false,
            ),
        };
        drop(l);
        log::info!(event = "update", phase = s.phase.as_str(); "update: the end said on the screen ({})", s.phase);
        *self.update_result_shown.borrow_mut() = key;
        self.wake(WakeSource::Touch);
        self.screen.show_update_result(&title, &text, ok);
        // Done: the character's bow and the success sound, as for a house command.
        if ok {
            self.motion.borrow_mut().seq.done(Instant::now());
            self.send(UiEvent::Success);
        }
    }

    /// OK on how the install ended: not said again, and home.
    pub(super) fn update_result_seen(&self) {
        let key = self.update_result_shown.borrow().clone();
        if let Some(dir) = self.opts.state_dir.as_deref() {
            let _ = std::fs::write(crate::update::dir(dir).join("seen"), format!("{key}\n"));
        }
        if let Some(me) = self.this.borrow().upgrade() {
            me.screen.set_page("home");
            me.on_page("home");
        }
    }

    /// Install: the request to the root service (update.rs); the page follows its status.
    pub(super) fn update_install(&self) {
        let (Some(u), Some(dir)) = (&self.updater, self.opts.state_dir.as_deref()) else {
            return;
        };
        let Some(r) = u.state().latest else {
            return;
        };
        match crate::update::request(dir, &r.tag, &r.sha256) {
            Ok(()) => {
                log::info!(event = "update", version = r.version.as_str(); "update: {} asked", r.version)
            }
            Err(e) => log::warn!(event = "update"; "update: asking for {}: {e}", r.version),
        }
        self.refresh_update();
    }
}

/// How often the installer's status is read, for how an install ends…
pub(super) const UPDATE_WATCH: Duration = Duration::from_secs(3);

/// … and while it installs: its restart is announced seconds before.
const UPDATE_WATCH_INSTALLING: Duration = Duration::from_millis(500);

/// The install under way on a device held to its room: the Updates page's steps, with none of its
/// buttons, so it needs no PIN. It is there only while they go on ([`Ui::watch_update`]).
pub(super) const UPDATING: &str = "updating";

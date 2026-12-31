// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The poses to download and the ones that follow a card.

use super::*;

impl<S: Screen> Ui<S> {
    /// The poses switched on and off.
    pub(super) fn wire_poses(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_pose_toggled(move |name, on| {
            if let Some(ui) = ui.upgrade() {
                ui.pose_toggled(&name, on);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_poses_check(move || {
            if let Some(ui) = ui.upgrade() {
                ui.poses_refresh();
            }
        });
    }

    /// A downloaded pose came or went: read again, and shown again if a card asks for it.
    fn pose_files_changed(&self, name: &str) {
        {
            let mut cp = self.card_pose.borrow_mut();
            cp.1.remove(name);
            if cp.0.as_ref().is_some_and(|l| l.name() == name) {
                // Taken again by render_card_pose (the new picture, or the character's own).
                cp.0 = None;
            }
        }
        self.render_card_pose();
    }

    /// The pose of Home Assistant's cards (`pose` of `home_companion_card`, the last card that
    /// has one): a downloaded pose of that name first, else the character's own of the state of
    /// that name, instead of the moment's pose while such a card shows (by day; not on the
    /// settings and More pages). A name it has neither of is as no pose.
    pub(super) fn render_card_pose(&self) {
        let want = self.desk.borrow().ha_cards.pose().map(String::from);
        let look = want.and_then(|name| {
            let downloaded = {
                let mut cp = self.card_pose.borrow_mut();
                cp.1.entry(name.clone())
                    .or_insert_with(|| self.load_downloaded(&name))
                    .is_some()
            };
            let look = card_look_of(&name, downloaded, |s| self.character.has_pose(s));
            if look.is_none() {
                log::debug!("card pose {name:?}: no such pose");
            }
            look
        });
        if self.card_pose.borrow().0 == look {
            return;
        }
        if let Some(name) = look.as_ref().map(Look::name) {
            log::info!(event = "card_pose", pose = name; "card pose: {name}");
        }
        self.load_pose_animation(match &look {
            Some(Look::Downloaded(n)) => Some(n.as_str()),
            _ => None,
        });
        self.card_pose.borrow_mut().0 = look;
        if self.view.get() == Phase::Home && self.motion.borrow().loading_until.is_none() {
            if self.opts.demo.is_some() {
                self.set_pose(&self.screen, State::Idle);
            } else {
                self.show_home_pose();
            }
        }
    }

    /// The picture of the downloaded pose `name`, if there is one (drawn with idle's crop: it
    /// stands where the character does).
    fn load_downloaded(&self, name: &str) -> Option<Image> {
        let path = self.downloaded_dir()?.join(format!("{name}.png"));
        if !path.is_file() {
            return None;
        }
        let (_, crop) = self.character.pose(State::Idle);
        load_pose(&path, crop, self.character.background)
            .map_err(|e| log::warn!("card pose {name:?}: {e}"))
            .ok()
    }

    /// The animation of a downloaded pose (`<name>.toml` next to its picture, an animation table
    /// as in character.toml without its name, its `file` in the same directory): the old pose's
    /// sheet goes, the new one is decoded in the background and loops over the pose once it is
    /// there.
    fn load_pose_animation(&self, name: Option<&str>) {
        let mut m = self.motion.borrow_mut();
        m.pose_incoming = None;
        if m.clips.remove(anim::CARD_POSE).is_some() {
            m.seq.remove(anim::CARD_POSE);
            if matches!(m.shown, Show::Frame { clip, .. } if clip == anim::CARD_POSE) {
                m.shown = Show::Pose;
                m.playhead = None;
                self.screen.set_frame(Image::default());
            }
        }
        let Some(name) = name else { return };
        if self.opts.demo.is_some() || !self.opts.screen.animations {
            return;
        }
        let Some(dir) = self.downloaded_dir() else {
            return;
        };
        let path = dir.join(format!("{name}.toml"));
        let Ok(text) = std::fs::read_to_string(&path) else {
            return; // a still pose
        };
        match pose_animation(&text, &dir) {
            Ok(a) => {
                log::info!("pose {name:?}: animation {}", a.file.display());
                m.pose_incoming = Some(self.load_sheets(vec![a]));
            }
            Err(e) => log::warn!("{}: {e} (the pose stays still)", path.display()),
        }
    }

    /// Settings → Advanced → Poses opened, or "Look again": the catalogue is read again.
    pub(super) fn poses_refresh(&self) {
        let Some((tx, _)) = &self.pose_downloads else {
            self.render_poses();
            return;
        };
        {
            let mut v = self.pose_view.borrow_mut();
            v.catalogue = None;
            v.failed = None;
        }
        let _ = tx.send(crate::poses::Cmd::Refresh);
        self.render_poses();
    }

    /// A pose's switch: download it (on) or take it away (off).
    pub(super) fn pose_toggled(&self, name: &str, on: bool) {
        let Some((tx, _)) = &self.pose_downloads else {
            return;
        };
        if self.pose_view.borrow().busy.is_some() {
            return;
        }
        {
            let mut v = self.pose_view.borrow_mut();
            v.failed = None;
            // The turning sign at once, before the thread says so.
            if on {
                v.busy = Some(name.to_string());
            }
        }
        let _ = tx.send(if on {
            crate::poses::Cmd::Install(name.to_string())
        } else {
            crate::poses::Cmd::Remove(name.to_string())
        });
        self.render_poses();
    }

    /// What the downloads' thread says.
    pub(super) fn poll_poses(&self) {
        let Some((_, rx)) = &self.pose_downloads else {
            return;
        };
        let mut changed = Vec::new();
        let mut any = false;
        while let Ok(m) = rx.borrow().try_recv() {
            any = true;
            let mut v = self.pose_view.borrow_mut();
            match m {
                crate::poses::Msg::Catalogue(c) => v.catalogue = Some(c),
                crate::poses::Msg::Busy(b) => v.busy = b,
                crate::poses::Msg::Changed(n) => changed.push(n),
                crate::poses::Msg::Failed(n, why) => v.failed = Some((n, why)),
            }
        }
        for n in changed {
            self.pose_files_changed(&n);
        }
        if any {
            self.render_poses();
        }
    }

    /// Settings → Advanced → Poses and its row: the catalogue with a switch per pose, what is going on,
    /// how many are installed.
    pub(super) fn render_poses(&self) {
        if self.opts.demo.is_some() {
            return self.render_poses_demo();
        }
        let l = self.locale.borrow();
        let lang = l.code.clone();
        let dir = self.downloaded_dir();
        let installed = |n: &str| {
            dir.as_deref()
                .is_some_and(|d| crate::poses::installed(d, n))
        };
        let count = dir
            .as_deref()
            .and_then(|d| std::fs::read_dir(d).ok())
            .map(|it| {
                it.filter_map(Result::ok)
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_string();
                        n.ends_with(".png") && !n.ends_with("-anim.png")
                    })
                    .count()
            })
            .unwrap_or(0);
        self.screen.set_poses_value(&if count > 0 {
            l.text("poses_installed").replace("{n}", &count.to_string())
        } else {
            String::new()
        });
        let v = self.pose_view.borrow();
        let poses = match &v.catalogue {
            Some(Ok(s)) => s.as_slice(),
            _ => &[],
        };
        let title = |n: &str| {
            poses
                .iter()
                .find(|s| s.name == n)
                .map(|s| s.title(&lang))
                .unwrap_or_else(|| n.to_string())
        };
        let mb = |bytes: u64| format!("{:.1} MB", bytes as f64 / 1_048_576.0);
        let mut rows: Vec<super::super::PoseRowData> = poses
            .iter()
            .map(|s| {
                (
                    s.name.clone(),
                    s.title(&lang),
                    mb(s.size()),
                    installed(&s.name),
                    v.busy.as_deref() == Some(s.name.as_str()),
                )
            })
            .collect();
        // Installed poses the catalogue no longer lists (renamed, withdrawn): still there to take
        // away. Only against a catalogue that was read: while looking, every pose is unknown.
        if let (Some(Ok(_)), Some(d)) = (&v.catalogue, dir.as_deref()) {
            let known: Vec<&str> = poses.iter().map(|s| s.name.as_str()).collect();
            for (name, size) in crate::poses::unlisted(d, &known) {
                let value = l.text("poses_unlisted").replace("{size}", &mb(size));
                rows.push((name.clone(), name, value, true, false));
            }
        }
        self.screen.set_pose_rows(&rows);
        self.screen.set_poses_busy(v.busy.is_some());
        let state = if let Some(b) = &v.busy {
            l.text("poses_busy").replace("{title}", &title(b))
        } else if let Some((n, why)) = &v.failed {
            l.text("poses_failed_one")
                .replace("{title}", &title(n))
                .replace("{why}", why)
        } else {
            match &v.catalogue {
                None if self.pose_downloads.is_some() => l.text("poses_loading").to_string(),
                Some(Err(_)) => l.text("poses_failed").to_string(),
                Some(Ok(s)) if s.is_empty() => l.text("poses_none").to_string(),
                None => l.text("poses_none").to_string(),
                Some(Ok(_)) => String::new(),
            }
        };
        self.screen.set_poses_state(&state);
    }

    /// `--state poses`: the page on sample data (two of four installed, one downloading).
    pub(super) fn render_poses_demo(&self) {
        let l = self.locale.borrow();
        let rows: Vec<super::super::PoseRowData> = [
            ("laundry", "Laundry", "7.2 MB", true, false),
            ("barbecue", "Barbecue", "4.1 MB", false, true),
            ("waste", "Rubbish out", "5.3 MB", true, false),
            ("vacuum", "Robot vacuum", "4.4 MB", false, false),
        ]
        .iter()
        .map(|(n, t, v, on, busy)| (n.to_string(), t.to_string(), v.to_string(), *on, *busy))
        .collect();
        self.screen.set_pose_rows(&rows);
        self.screen.set_poses_busy(true);
        self.screen
            .set_poses_state(&l.text("poses_busy").replace("{title}", "Barbecue"));
        self.screen
            .set_poses_value(&l.text("poses_installed").replace("{n}", "2"));
    }

    /// Where the downloaded poses are (Settings → Advanced → Poses): `<state_dir>/poses/<character>/`.
    fn downloaded_dir(&self) -> Option<PathBuf> {
        let state = self.opts.state_dir.as_ref()?;
        Some(crate::poses::dir(state, &self.character.id))
    }
}

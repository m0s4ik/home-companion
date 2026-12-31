// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `UpdateState` (ui/state/update.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_update(&self, u: &UpdateView) {
            let to = self.global::<$m::UpdateState>();
            to.set_update_facts(u.facts.as_str().into());
            to.set_update_state(u.state.as_str().into());
            to.set_update_notes(u.notes.as_str().into());
            to.set_update_sha(u.sha.as_str().into());
            to.set_update_attention(u.attention);
            to.set_update_install(u.install.as_str().into());
            to.set_update_busy(u.busy);
            to.set_update_question(u.question.as_str().into());
            to.set_update_confirm_text(u.confirm.as_str().into());
            let steps: Vec<$m::UpdateStep> = u
                .steps
                .iter()
                .map(|s| $m::UpdateStep {
                    label: s.label.as_str().into(),
                    detail: s.detail.as_str().into(),
                    state: s.state.into(),
                })
                .collect();
            let shown = to.get_update_steps();
            if let Some(new) = rewrite(&shown, steps) {
                to.set_update_steps(new);
            }
            to.set_update_progress(u.progress);
            to.set_update_switch_shown(u.prerelease.is_some());
            to.set_update_prerelease(u.prerelease.unwrap_or(false));
        }
        fn set_update_held(&self, held: bool) {
            self.global::<$m::UpdateState>().set_update_held(held)
        }
        fn on_update_check(&self, f: impl Fn() + 'static) {
            self.global::<$m::UpdateState>().on_update_check(f)
        }
        fn on_update_install(&self, f: impl Fn() + 'static) {
            self.global::<$m::UpdateState>()
                .on_update_install_clicked(f)
        }
        fn on_update_prerelease(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::UpdateState>()
                .on_update_prerelease_changed(f)
        }
        fn show_update_result(&self, title: &str, text: &str, ok: bool) {
            self.global::<$m::UpdateState>()
                .set_update_result_title(title.into());
            self.global::<$m::UpdateState>()
                .set_update_result_text(text.into());
            self.global::<$m::UpdateState>().set_update_result_ok(ok);
            self.global::<$m::AppState>()
                .set_dialog("update-result".into());
        }
        fn on_update_result_seen(&self, f: impl Fn() + 'static) {
            self.global::<$m::UpdateState>().on_update_result_seen(f)
        }
        fn set_restart(&self, v: Option<&$crate::ui::restart::RestartView>) {
            let state = self.global::<$m::UpdateState>();
            if let Some(v) = v {
                state.set_restart_title(v.title.as_str().into());
                state.set_restart_text(v.text.as_str().into());
                state.set_restart_note(v.note.as_str().into());
            }
            state.set_restart_shown(v.is_some());
        }
        fn set_restart_left(&self, seconds: i32, left: f32) {
            let state = self.global::<$m::UpdateState>();
            state.set_restart_seconds(seconds);
            state.set_restart_left(left);
        }
    };
}
pub(in crate::ui::bridge) use methods;

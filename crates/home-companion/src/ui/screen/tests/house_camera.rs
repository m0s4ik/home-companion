// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A card with a camera and its page, against a fake Home Assistant (house_camera_ui.rs).

use super::*;
use crate::brain_link::View;
use crate::ha::events::{CardEvent, HaCard};
use crate::ha::hub::{HubCmd, HubMsg};
use crate::ha::still::tests::{Answer, FakeCameras, picture};
use crate::ui::screen::house_camera_ui::CARD_LIVE;
use crate::ui::sw::CompanionWindow;

/// Where the column and its cards start on a 1280 x 800 screen (design/tokens.slint).
const COLUMN: f32 = 424.0;
const WIDTH: f32 = 808.0;
const CARDS: f32 = 312.0;

struct Door {
    ui: Rc<Ui<CompanionWindow>>,
    dir: PathBuf,
    ha: FakeCameras,
    fired: std::sync::mpsc::Receiver<HubCmd>,
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Door {
    fn new(name: &str, answer: Answer) -> Door {
        let (ui, dir) = headless_ui(&format!("house-camera-{name}"));
        let ha = FakeCameras::start(answer);
        ui.set_cameras(ha.cameras(&dir));
        ui.ha_linked.set(true);
        let (hub, fired) = std::sync::mpsc::channel();
        ui.set_hub(hub, Vec::new());
        ui.apply_hub(HubMsg::Link {
            up: true,
            last_seen: 0,
        });
        ui.motion.borrow_mut().loading_until = None;
        Door { ui, dir, ha, fired }
    }

    fn card(&self, text: &str) {
        self.card_of("Front door", text);
    }

    fn card_of(&self, title: &str, text: &str) {
        self.ui.apply_hub(HubMsg::Card(CardEvent::Show(HaCard {
            id: Some("door".into()),
            title: Some(title.into()),
            text: text.into(),
            camera: Some("camera.front_door".into()),
            quiet: true,
            ..Default::default()
        })));
    }

    fn away(&self) {
        self.ui
            .apply_hub(HubMsg::Card(CardEvent::Dismiss("door".into())));
    }

    /// The screen's loop until `done` (10 s at most).
    fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let t = Instant::now();
        while !done(self) {
            assert!(t.elapsed() < Duration::from_secs(10), "{what}");
            self.ui.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Longer than from one picture to the next: nothing more is asked.
    fn quiet(&self, why: &str) {
        self.ui.poll();
        // One request may have been on its way.
        std::thread::sleep(Duration::from_millis(100));
        let asked = self.ha.asked();
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(1400) {
            self.ui.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(self.ha.asked(), asked, "{why}");
        assert!(!self.shown(), "{why}");
    }

    fn shown(&self) -> bool {
        assert_eq!(
            self.ui.house_camera_shown(),
            self.ui.screen.house_camera().get_shown()
        );
        self.ui.house_camera_shown()
    }

    fn page(&self) -> String {
        self.ui.screen.get_page()
    }

    fn last_request(&self) -> String {
        let r = self.ha.requests.lock().unwrap();
        r.last().unwrap().lines().next().unwrap().to_string()
    }

    fn oks(&self) -> usize {
        self.fired
            .try_iter()
            .filter(
                |c| matches!(c, HubCmd::Fire { event_type, .. } if event_type == "home_companion_card_ok"),
            )
            .count()
    }
}

/// The card shows the picture and asks again; a touch opens the page, larger; back, the card.
#[test]
fn the_card_shows_the_picture_and_a_touch_its_page() {
    let d = Door::new("card", picture(480, 270));
    d.card("Someone rang");
    assert_eq!(d.ui.screen.home().get_cards_slots(), 2);
    d.until("a picture", Door::shown);
    assert!(
        d.last_request()
            .contains("camera.front_door?width=292&height=164 ")
    );
    let shown = d.ui.screen.house_camera().get_picture().size();
    assert_eq!((shown.width, shown.height), (292, 164));
    d.until("a second one", |d| d.ha.asked() >= 2);

    // On the picture, at the card's left.
    tap_on(&d.ui.screen, COLUMN + 100.0, CARDS + 80.0);
    assert_eq!(d.page(), "house-camera");
    let state = d.ui.screen.house_camera();
    assert_eq!(state.get_title(), "Front door");
    // The small one stays until the large one is here.
    d.ui.poll();
    assert!(d.shown());
    d.until("the large picture", |d| {
        d.ui.screen.house_camera().get_picture().size().width > 292
    });
    let large = state.get_picture().size();
    assert_eq!((large.width, large.height), (808, 455));
    // The card sent again: the page follows it.
    d.card_of("Garden gate", "They went round the back");
    d.ui.poll();
    assert_eq!(state.get_title(), "Garden gate");
    assert_eq!(d.page(), "house-camera");

    // The header's arrow.
    tap_on(&d.ui.screen, COLUMN + 24.0, 64.0);
    assert_eq!(d.page(), "home");
    d.until("the card's picture again", |d| {
        d.last_request().contains("width=292")
    });
    // The card closed by Home Assistant: no more requests, no picture in memory.
    d.away();
    d.quiet("the card is gone");
    assert_eq!(d.oks(), 0);
}

/// The two OKs, touched where they are: the card goes and Home Assistant is told, once.
#[test]
fn ok_on_the_card_and_on_the_page() {
    let d = Door::new("ok", picture(480, 270));
    d.card("Someone rang");
    d.ui.cards_settled();
    // Bottom right of the card.
    tap_on(&d.ui.screen, COLUMN + WIDTH - 60.0, CARDS + 188.0 - 40.0);
    assert_eq!((d.page().as_str(), d.oks()), ("home", 1));
    assert!(d.ui.desk.borrow().ha_cards.is_empty());

    d.card("Someone rang");
    tap_on(&d.ui.screen, COLUMN + 100.0, CARDS + 80.0);
    assert_eq!(d.page(), "house-camera");
    // The middle place of the band.
    tap_on(&d.ui.screen, COLUMN + WIDTH / 2.0, 640.0 + 50.0);
    assert_eq!((d.page().as_str(), d.oks()), ("home", 1));
    assert!(d.ui.desk.borrow().ha_cards.is_empty());
    d.quiet("OK");
}

/// Closed while the picture is on its way: nothing shows later. The page of a card taken away
/// goes home.
#[test]
fn closed_while_loading() {
    let d = Door::new("closed", Answer::Drips);
    d.card("Someone rang");
    d.until("a request", |d| d.ha.asked() == 1);
    d.ui.screen.house_camera().invoke_open(0);
    assert_eq!(d.page(), "house-camera");
    assert_eq!(d.ui.screen.house_camera().get_note(), "One moment…");
    d.until("the page's request", |d| d.ha.asked() == 2);
    d.away();
    d.ui.poll();
    assert_eq!(d.page(), "home");
    d.quiet("closed while loading");
}

/// A camera that does not answer: the card keeps its words, the page says it; back, it shows.
#[test]
fn no_answer_says_nothing_alarming() {
    let gone = Answer::Http(404, "text/plain", b"404: Not Found".into());
    let d = Door::new("gone", gone.clone());
    d.card("Someone rang");
    d.ui.screen.house_camera().invoke_open(0);
    d.until("the note", |d| {
        d.ui.screen.house_camera().get_note() == "The camera is not answering."
    });
    assert!(!d.shown());
    for bad in [
        picture(2560, 1440),
        Answer::Http(200, "text/html", b"<html>login</html>".into()),
    ] {
        *d.ha.answer.lock().unwrap() = bad;
        let asked = d.ha.asked();
        // Out and in again: asked at once, without waiting for the retry.
        d.ui.screen.set_page("home");
        d.ui.poll();
        d.ui.screen.house_camera().invoke_open(0);
        d.until("the note again", |d| {
            d.ha.asked() > asked
                && d.ui.screen.house_camera().get_note() == "The camera is not answering."
        });
        assert!(!d.shown());
    }
    *d.ha.answer.lock().unwrap() = picture(480, 270);
    d.until("the camera back", Door::shown);
    assert_eq!(d.ui.screen.house_camera().get_note(), "");
    // Gone again: what it saw is not shown as if it were now.
    *d.ha.answer.lock().unwrap() = gone;
    d.until("the old picture away", |d| !d.shown());
}

/// A refused token is not asked again and again: Home Assistant would ban this device.
#[test]
fn a_refused_token_is_asked_once() {
    let d = Door::new(
        "refused",
        Answer::Http(401, "text/plain", b"401: Unauthorized".into()),
    );
    d.card("Someone rang");
    d.until("a request", |d| {
        d.ha.asked() == 1 && d.ui.house_camera.borrow().refused.is_some()
    });
    d.quiet("refused");
    d.ui.screen.house_camera().invoke_open(0);
    d.quiet("refused, on the page");
    assert_eq!(d.ha.asked(), 1);
    assert_eq!(
        d.ui.screen.house_camera().get_note(),
        "The camera is not answering."
    );
}

/// Nothing is asked when nobody can see it, and what was seen goes.
#[test]
fn only_while_it_is_seen() {
    let d = Door::new("seen", picture(480, 270));
    d.card("Someone rang");
    d.until("a picture", Door::shown);
    d.ui.screen.set_page("timers");
    d.quiet("another page");
    d.ui.screen.set_page("home");
    d.until("back", Door::shown);
    d.ui.screen.set_control_open(true);
    d.quiet("the controls over it");
    d.ui.screen.set_control_open(false);
    d.until("back", Door::shown);
    d.ui.screen_off();
    d.quiet("the screen off");
    d.ui.wake(WakeSource::Touch);
    d.until("awake", Door::shown);

    // Left there: hours later, with the screen dim, no more.
    let now = Instant::now();
    d.ui.desk.borrow_mut().touched = None;
    let later = now + CARD_LIVE + Duration::from_secs(3600);
    assert!(d.ui.house_camera_seen(now).is_some());
    assert!(d.ui.house_camera_seen(later).is_none());
    // Not linked: no token to use.
    d.ui.ha_linked.set(false);
    d.quiet("not linked");
}

/// The picture is not written in a screenshot.
#[test]
fn the_picture_stays_on_the_screen() {
    let d = Door::new("private", picture(480, 270));
    d.card("Someone rang");
    let png = |n: &str| {
        let p = d.dir.join(n);
        d.ui.save_png(&p).unwrap();
        image::open(p).unwrap().into_rgba8()
    };
    let without = png("before.png");
    d.until("a picture", Door::shown);
    let with = png("with.png");
    let place = |i: &image::RgbaImage| {
        image::imageops::crop_imm(i, 424 + 12, 312 + 12, 292, 164)
            .to_image()
            .into_raw()
    };
    assert!(
        place(&without) == place(&with),
        "the picture is in the file"
    );
    assert!(d.shown());
}

/// "Show me the front door" on a device without Home Assistant's view.
#[test]
fn by_voice_the_page_opens_without_a_card() {
    let d = Door::new("voice", picture(480, 270));
    d.ui.view_by_voice(View::Camera("camera.front_door".into()));
    assert_eq!(d.page(), "house-camera");
    let state = d.ui.screen.house_camera();
    assert_eq!(
        (state.get_title().as_str(), state.get_has_card()),
        ("Camera", false)
    );
    d.until("a picture", Door::shown);
    // There is no OK there.
    tap_on(&d.ui.screen, COLUMN + WIDTH / 2.0, 640.0 + 50.0);
    assert_eq!(d.page(), "house-camera");
    tap_on(&d.ui.screen, COLUMN + 24.0, 64.0);
    assert_eq!(d.page(), "home");
    d.quiet("back home");
    d.ui.view_by_voice(View::Camera("camera.a/../b".into()));
    assert_eq!(d.page(), "home");
}

impl Door {
    /// What the renderer's loop does.
    fn round(&self) {
        self.ui.poll();
        self.ui.sync_remote();
    }

    /// The capture may read nothing now.
    fn unread(&self) -> bool {
        let r = self.ui.remote.borrow();
        r.capture.as_ref().unwrap().hidden()
    }

    fn remote(&self, on: bool) {
        let c = crate::panel::remote::Controller {
            hash: "h".into(),
            agent: Default::default(),
            peer: "192.0.2.24".into(),
            since: Instant::now(),
            seen: Instant::now(),
            allowed: true,
        };
        self.ui.remote_changed_now(on.then_some(&c));
    }
}

/// A remote session starts over the picture: nothing is sent until it is gone, then the card is seen
/// and touched from the browser without it, and no camera is asked. After it, the picture is back if
/// the card is still of now.
#[test]
fn a_remote_session_has_the_card_without_its_picture() {
    let d = Door::new("remote", picture(480, 270));
    d.ui.set_remote_io(
        crate::ui::capture::Capture::unavailable("renderer"),
        Default::default(),
    );
    d.round();
    d.card("Someone rang");
    d.until("a picture", Door::shown);

    d.remote(true);
    // The first moment: the picture is there, so nothing may be read.
    assert!(d.shown());
    assert!(d.unread());
    assert_eq!(d.ui.remote_hidden_now(), Some("camera"));
    d.round();
    assert!(!d.shown());
    assert!(!d.unread());
    assert_eq!(d.ui.remote_hidden_now(), None);
    let epoch = d.ui.remote.borrow().epoch;
    assert!(d.ui.remote_accepts(epoch));
    assert_eq!(d.ui.screen.home().get_cards_slots(), 2);
    d.quiet("a remote session");

    // The page: its picture, never sent; back, nothing is sent until it is gone.
    d.ui.screen.house_camera().invoke_open(0);
    d.round();
    assert!(d.unread());
    d.until("the page's picture", |d| {
        assert!(d.ui.remote_hidden_now().is_some());
        d.shown()
    });
    d.ui.screen.set_page("home");
    d.ui.sync_remote();
    assert!(d.unread());
    d.round();
    assert!(!d.shown() && !d.unread());

    // Over: the picture is back.
    d.remote(false);
    d.until("the picture back", Door::shown);

    // Over for a card left there for long: the screen still awake for the session is nobody's look.
    d.remote(true);
    d.round();
    d.remote(false);
    let old = Instant::now().checked_sub(CARD_LIVE + Duration::from_secs(1));
    d.ui.house_camera.borrow_mut().came = old;
    d.ui.desk.borrow_mut().touched = None;
    assert!(d.ui.motion.borrow().awake.is_awake(Instant::now()));
    d.quiet("an old card after a session");
    // The browser's touch on OK, during one.
    d.remote(true);
    d.round();
    d.ui.wake(WakeSource::Touch);
    tap_on(&d.ui.screen, COLUMN + WIDTH - 60.0, CARDS + 188.0 - 40.0);
    assert_eq!(d.oks(), 1);
}

/// Back from a suspend nothing of before is on the screen, not even before the next round.
#[test]
fn a_suspend_takes_the_picture_away() {
    let d = Door::new("suspend", picture(480, 270));
    d.card("Someone rang");
    d.until("a picture", Door::shown);
    d.ui.apply(UiCommand::Suspending);
    assert!(!d.shown());
    assert!(d.ui.house_camera.borrow().watch.is_none());
    d.ui.apply(UiCommand::Resumed);
    assert!(!d.shown());
    d.until("one of now", Door::shown);
}

/// Opened by voice long after the last touch, the page is not left at the next second.
#[test]
fn by_voice_the_page_stays() {
    let d = Door::new("voice-stays", picture(480, 270));
    d.ui.desk.borrow_mut().touched = None;
    d.ui.view_by_voice(View::Camera("camera.front_door".into()));
    d.ui.tick_clock();
    assert_eq!(d.page(), "house-camera");
}

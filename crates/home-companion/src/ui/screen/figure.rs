// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The character on the screen: its poses, its lamp, its clips, the light it stands in, what it shows of
//! the core's phase.

use super::*;

/// A pose picture cropped to `crop`, as a Slint image (RGBA). Pixels within
/// [`PLATE_TOLERANCE`] of `bg` become exactly `bg`: the pictures' backgrounds are a shade off
/// the window's, which shows as a faint rectangle around the stage on the panel in the dark.
pub fn load_pose(path: &Path, crop: Crop, bg: Rgb) -> Result<Image, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("png too large")?];
    let info = reader
        .next_frame(&mut data)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let channels = info.color_type.samples();
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(crop.width(), crop.height());
    let out = buf.make_mut_slice();
    for y in 0..crop.height() {
        let row = &data[(crop.y0 + y) as usize * info.line_size..];
        for x in 0..crop.width() {
            let p = &row[(crop.x0 + x) as usize * channels..];
            let a = if channels == 4 { p[3] } else { 255 };
            let mut px = [p[0], p[1], p[2], a];
            character::flatten(&mut px, bg, PLATE_TOLERANCE);
            out[(y * crop.width() + x) as usize] = Rgba8Pixel {
                r: px[0],
                g: px[1],
                b: px[2],
                a,
            };
        }
    }
    Ok(Image::from_rgba8(buf))
}

/// A pose of the character on the home: one of its own (by state), or one downloaded from
/// Settings → Advanced → Poses (by name, src/poses.rs) that a card of Home Assistant asks for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Look {
    Own(State),
    Downloaded(String),
}

impl Look {
    pub(super) fn name(&self) -> &str {
        match self {
            Look::Own(s) => s.name(),
            Look::Downloaded(n) => n,
        }
    }
}

/// The state of that name (`working`, `nod`), as in character.toml.
fn state_named(name: &str) -> Option<State> {
    State::ALL.into_iter().find(|s| s.name() == name)
}

/// The pose a clip is aligned on, when its name alone says it.
fn clip_state(name: &str) -> Option<State> {
    match name {
        // The night clips are aligned on idle too (they start or end there).
        "loading" | "wake" | "idle" | "idle_2" | "idle_3" | "idle_4" | "idle_5" | "fall_asleep"
        | "sleeping" | "wake_from_sleep" | "settings_in" | "settings_hold" | "settings_out" => {
            Some(State::Idle)
        }
        // The pull at the lamp's cord and the laptop start from idle.
        anim::CORD
        | "ha_in"
        | "ha_hold"
        | "ha_type_in"
        | "ha_type"
        | "ha_type_out"
        | "ha_out"
        | "link_in"
        | "link_hold"
        | "link_out"
        | "satisfied_in"
        | "satisfied_hold"
        | "satisfied_out"
        | "nod" => Some(State::Idle),
        // A downloaded pose is drawn as the idle pose is (render_card_pose).
        anim::CARD_POSE => Some(State::Idle),
        "offline" => Some(State::Offline),
        _ => None,
    }
}

/// What a card's `pose: <name>` shows: the downloaded pose of that name first, else the
/// character's own pose of the state of that name (`has_pose`); None: neither, the card shows
/// alone.
pub(super) fn card_look_of(
    name: &str,
    downloaded: bool,
    has_pose: impl Fn(State) -> bool,
) -> Option<Look> {
    if downloaded {
        return Some(Look::Downloaded(name.to_string()));
    }
    state_named(name).filter(|s| has_pose(*s)).map(Look::Own)
}

/// The home's pose: a card's pose in place of the moment's (`moment`), except on the pages with
/// their own animation ([`paged`]), where only the moment's link and working poses show
/// (`Ui::home_state`).
pub(super) fn home_look_of(card: Option<Look>, paged: bool, moment: State) -> Look {
    match card {
        Some(l) if !paged => l,
        _ => Look::Own(moment),
    }
}

/// A downloaded pose's animation table (`<name>.toml`): `file` (in `dir`), `size`, `frames`, `fps`,
/// `pause` (optional) and `rect`, as an animation of character.toml.
pub(super) fn pose_animation(text: &str, dir: &Path) -> Result<Animation, String> {
    let r: character::RawAnimation = toml::from_str(text).map_err(|e| e.to_string())?;
    if r.file.contains('/') || r.file.contains("..") {
        return Err(format!("file = {:?}: a file next to the pose", r.file));
    }
    if r.frames[1] <= r.frames[0] || !(r.fps > 0.0 && r.fps <= 60.0) {
        return Err("frames = [first, end] with end > first, fps 1 to 60".into());
    }
    let file = dir.join(&r.file);
    Ok(r.named(anim::CARD_POSE, file))
}

/// A whole picture of the character that is not a pose (the do not disturb prop), with the
/// background snapped as the poses'; none (an empty image) when the character has no such file.
pub(super) fn load_prop(path: &Path, bg: Rgb) -> Image {
    if !path.exists() {
        return Image::default();
    }
    let size = std::fs::File::open(path)
        .map_err(|e| e.to_string())
        .and_then(|f| {
            png::Decoder::new(std::io::BufReader::new(f))
                .read_info()
                .map(|r| (r.info().width, r.info().height))
                .map_err(|e| e.to_string())
        });
    match size.and_then(|(w, h)| {
        load_pose(
            path,
            Crop {
                x0: 0,
                y0: 0,
                x1: w,
                y1: h,
            },
            bg,
        )
    }) {
        Ok(i) => i,
        Err(e) => {
            log::warn!("{}: {e}", path.display());
            Image::default()
        }
    }
}

/// The lamp of the microphone switched off (none: the character has none), out: its layers, and its
/// place over the idle pose, in heights of the character, from its middle and its top.
pub(super) fn load_lamp<S: Screen>(app: &S, c: &Character) -> Option<LampArt> {
    let art = LampArt::new(c.lamp.as_ref()?, |p| {
        load_prop(p, c.background)
            .to_rgba8()
            .filter(|p| p.width() > 0)
    })?;
    let (_, crop) = c.pose(State::Idle);
    let h = crop.height() as f32;
    let [x0, y0, x1, y1] = art.rect();
    let middle = (crop.x0 + crop.x1) as f32 / 2.0;
    app.set_lamp_rect(
        (x0 - middle) / h,
        (y0 - crop.y0 as f32) / h,
        (x1 - x0) / h,
        (y1 - y0) / h,
    );
    Some(art)
}

impl<S: Screen> Ui<S> {
    pub(super) fn stage(&self) -> stage::Stage {
        stage::Stage {
            width: self.screen.get_character_cx() * 2.0,
            top: self.screen.get_character_top(),
            height: self.screen.get_character_height(),
        }
    }

    /// Where the character's pose of a state stands, its own frames with it, and the wide stage
    /// if it takes it.
    fn place_of(&self, state: State) -> (character::Crop, stage::Place, Option<stage::Wide>) {
        let (_, crop) = self.character.pose(state);
        // Its frames are the same scene. Idle, and what starts from it, stand where the crop
        // puts them.
        let figure = if state == State::Idle || !self.character.has_pose(state) {
            None
        } else {
            let mut figures = self.figures.borrow_mut();
            let f = figures.entry(state).or_insert_with(|| {
                stage::figure(&self.pose(state), crop, self.character.background).map(Rc::new)
            });
            f.clone()
        };
        let s = self.stage();
        // The desk makes room for a scene that stays (Home Assistant away); it does not move to
        // and fro for one that lasts a moment (a conversation, a ringing timer).
        if stage::rests(state)
            && let Some(f) = &figure
            && let Some(w) = stage::place_wide(s, crop, f, self.screen.get_scene_room())
        {
            return (crop, w.place, Some(w));
        }
        (crop, stage::place(s, crop, figure.map(|f| f.bounds)), None)
    }

    fn put_pose(&self, app: &S, state: State, image: Image) {
        let s = self.stage();
        let (crop, p, wide) = self.place_of(state);
        app.set_wide_stage(wide.is_some());
        if let Some(w) = wide {
            app.set_scene_page(w.page_scale, w.left, w.floor);
        }
        app.set_pose_place(
            p.scale * crop.height() as f32 / s.height,
            p.left + crop.width() as f32 * p.scale / 2.0 - s.width / 2.0,
            p.top - s.top,
        );
        app.set_pose(image);
    }

    pub(super) fn set_pose(&self, app: &S, state: State) {
        self.posed.set(state);
        if state == State::Idle && self.desk.borrow().night_shown {
            let night = self.night_pose();
            self.put_pose(app, State::Idle, night);
            return;
        }
        // The home's pose (a card's, or the moment's), and a card's while an announcement is
        // said over it (the probe's temperature over Alfred at the barbecue).
        let look = if state == State::Idle {
            Some(self.home_look())
        } else if state == State::Speaking && self.announcing.get() {
            self.card_look()
        } else {
            None
        };
        match look {
            // A pose with its own clips in and out (the plug, satisfied) is drawn
            // by them (they start from idle, their loop holds it): under them, and before
            // them, the idle pose.
            Some(Look::Own(s)) if self.moves(s).is_none() => self.put_pose(app, s, self.pose(s)),
            Some(Look::Own(_)) => self.put_pose(app, State::Idle, self.pose(State::Idle)),
            Some(l) => self.put_pose(app, State::Idle, self.look_image(&l)),
            None => self.put_pose(app, state, self.pose(state)),
        }
    }

    /// The mode of a pose that comes and goes with its own clips: link (the plug) and satisfied,
    /// when animations are on and the character has all three clips of it. None: the still pose
    /// (with its loop, if any) as before.
    pub(super) fn moves(&self, s: State) -> Option<Mode> {
        let (mode, clips) = match s {
            State::Link => (Mode::Link, LINK_CLIPS),
            State::Satisfied => (Mode::Satisfied, SATISFIED_CLIPS),
            _ => return None,
        };
        (self.animated() && clips.iter().all(|n| self.character.animation(n).is_some()))
            .then_some(mode)
    }

    /// The character moves (not `--state`, animations on).
    pub(super) fn animated(&self) -> bool {
        self.opts.screen.animations && self.opts.demo.is_none()
    }

    /// The character's lamp lit while the microphone is off: on the home, seen, he pulls its cord;
    /// anywhere else (a page, a conversation, the night, Home Assistant's view) it changes at once
    /// (in the few frames its light takes).
    pub(super) fn light_lamp(&self, on: bool) {
        let seen = self.animated()
            && self.view.get() == Phase::Home
            && self.screen.get_page() == "home"
            && !super::super::webview::visible()
            && !self.mirror_shown();
        let pull = self
            .character
            .lamp
            .as_ref()
            .filter(|_| seen && self.character.animation(anim::CORD).is_some())
            .map(|l| l.pull);
        self.motion
            .borrow_mut()
            .seq
            .set_lamp(on, pull, Instant::now());
        self.step();
    }

    /// The lamp as bright as it is at `now`, its cord where the frame on screen has the hand.
    pub(super) fn draw_lamp(&self, now: Instant) {
        let Some(art) = &self.lamp else { return };
        let m = self.motion.borrow();
        let (light, glow) = m.seq.lamp_light(now);
        let of_255 = |v: f32| (v * 255.0).round() as u8;
        let play = m
            .playhead
            .as_ref()
            .filter(|p| light > 0.0 && m.shown != Show::Pose && p.clip.anim.name == anim::CORD);
        let drawn = (of_255(light), of_255(glow), play.map(|p| p.index));
        if self.lamp_drawn.replace(drawn) == drawn {
            return;
        }
        if light <= 0.0 {
            self.screen.set_lamp(Image::default());
            return;
        }
        let hand = play.map(|p| Hand {
            index: p.index,
            pixels: &p.pixels,
            width: p.clip.width() as usize,
            rect: p.clip.anim.rect,
        });
        self.screen
            .set_lamp(Image::from_rgba8(art.draw(light, glow, hand.as_ref())));
    }

    /// The nod is a clip played once on the home (else the still pose for [`NOD_FOR`]).
    fn nod_clip(&self) -> bool {
        self.animated() && self.character.animation("nod").is_some()
    }

    /// The pose a card of Home Assistant asks for, if the character has it.
    fn card_look(&self) -> Option<Look> {
        self.card_pose.borrow().0.clone()
    }

    /// The home's pose now: a card's (not on the pages with their own animation), else the
    /// moment's.
    pub(super) fn home_look(&self) -> Look {
        let page = self.screen.get_page();
        home_look_of(self.card_look(), paged(&page), self.home_state())
    }

    /// The picture of a pose: the character's own, or a downloaded one (drawn as idle is).
    fn look_image(&self, l: &Look) -> Image {
        match l {
            Look::Own(s) => self.pose(*s),
            Look::Downloaded(n) => {
                let picture = self.card_pose.borrow().1.get(n).cloned().flatten();
                picture.unwrap_or_else(|| self.pose(State::Idle))
            }
        }
    }

    /// How a pose moves on the home: a downloaded one with its own animation if it has one
    /// (`anim::CARD_POSE`), the character's own as `home_mode`.
    fn look_mode(&self, l: &Look) -> Mode {
        match l {
            Look::Own(s) => self.home_mode(*s),
            Look::Downloaded(_) => Mode::Loop(anim::CARD_POSE),
        }
    }

    /// The home's pose now: idle, or what the moment asks if the character has its pose (else
    /// idle, as without it).
    pub(super) fn home_state(&self) -> State {
        let now = Instant::now();
        let page = self.screen.get_page();
        let s = home_state_of(HomeMoment {
            linking: page.as_str() == "setup",
            working: self.update_going() || self.ha_page.borrow().busy,
            satisfied: self
                .satisfied
                .get()
                .is_some_and(|(from, until)| from <= now && now < until),
            nod: self.nod_until.get().is_some_and(|t| now < t),
        });
        // The pages with their own animation over idle: only a job or the link shows over them;
        // on the Home Assistant page its job is the laptop's typing (`motion_mode`).
        let over = match s {
            State::Link => true,
            State::Working => page.as_str() != "ha",
            _ => false,
        };
        if self.character.has_pose(s) && (!paged(&page) || over) {
            s
        } else {
            State::Idle
        }
    }

    /// How the home moves with its pose: `wake` and `idle` over idle, a pose with its own loop
    /// as in a conversation (the deck chair of `offline`), the others still (an
    /// idle clip would draw idle over them). The night's and the settings' clips are not
    /// decoded by day: their poses stay still here.
    fn home_mode(&self, s: State) -> Mode {
        if s == State::Idle {
            return Mode::Home;
        }
        if let Some(mode) = self.moves(s) {
            return mode;
        }
        self.character
            .state_animation(s)
            .and_then(|a| anim::static_name(&a.name))
            .filter(|n| !NIGHT_CLIPS.contains(n) && !lazy_clip(n))
            .map_or(Mode::Still, Mode::Loop)
    }

    /// The home's pose again when the moment or a card changed it (once a second, and when
    /// something that decides it changes).
    pub(super) fn refresh_home_pose(&self) {
        if self.home_look() != *self.home_pose.borrow() {
            self.show_home_pose();
        }
    }

    /// The home's pose drawn again, with its motion (when it changed, or its picture did).
    pub(super) fn show_home_pose(&self) {
        let l = self.home_look();
        *self.home_pose.borrow_mut() = l.clone();
        if self.view.get() != Phase::Home
            || self.motion.borrow().loading_until.is_some()
            || self.desk.borrow().night_shown
            || self.opts.demo.is_some()
        {
            return;
        }
        log::info!(event = "home_pose", pose = l.name(); "home pose: {}", l.name());
        self.set_pose(&self.screen, State::Idle);
        let mode = self.motion_mode(Phase::Home, State::Idle, false);
        self.motion.borrow_mut().seq.set_mode(mode, Instant::now());
        self.step();
    }

    /// A reflex was done: the nod, now on the home or when the home comes back.
    pub(super) fn nod(&self) {
        if self.nod_clip() {
            // The sequencer plays it on the home (now, after the clip under way, or when the
            // home comes back).
            self.motion.borrow_mut().seq.once("nod", Instant::now());
            self.step();
            return;
        }
        if self.view.get() == Phase::Home {
            self.nod_until.set(Some(Instant::now() + NOD_FOR));
            self.refresh_home_pose();
        } else {
            self.nod_pending.set(true);
        }
    }

    pub(super) fn pose(&self, state: State) -> Image {
        let mut cache = self.poses.borrow_mut();
        cache
            .entry(state)
            .or_insert_with(|| {
                let (path, crop) = self.character.pose(state);
                load_pose(path, crop, self.character.background).unwrap_or_else(|e| {
                    log::warn!("pose {}: {e}", state.name());
                    Image::default()
                })
            })
            .clone()
    }

    /// The character asleep: its `sleeping` pose, or idle dimmed (made once).
    pub(super) fn night_pose(&self) -> Image {
        if let Some(i) = self.night_pose.borrow().as_ref() {
            return i.clone();
        }
        let image = if self.character.has_pose(State::Sleeping) {
            self.pose(State::Sleeping)
        } else {
            dim(
                &self.pose(State::Idle),
                self.character.background,
                NIGHT_DIM,
            )
        };
        *self.night_pose.borrow_mut() = Some(image.clone());
        image
    }

    /// The layout drawn changed (`Screen::apply_layout`): what Rust places on the stage and in the
    /// widget, in the new one's pixels.
    pub(super) fn layout_changed(&self) {
        set_mouth(&self.screen, &self.character);
        self.set_pose(&self.screen, self.posed.get());
        let playing = {
            let m = self.motion.borrow();
            let clip = m.playhead.as_ref().map(|p| p.clip.clone());
            clip.filter(|_| m.shown != Show::Pose)
        };
        if let Some(c) = playing {
            let (x, y, w, h) = self.frame_rect(&c.anim);
            self.screen.set_frame_rect(x, y, w, h);
        }
        self.sunrise_again();
        self.render_board_widget();
        self.sounds_pads_fit();
    }

    /// Shows a phase: screen state, pose, idle phrase, animation, backlight.
    pub fn show(&self, p: Phase) {
        let now = Instant::now();
        self.phase.set(p);
        let link = self.link_now(now);
        self.link_state.set(link);
        // Home Assistant is up, only its connection to the satellite is missing: a card says
        // so on the home as it is, not the scene of a Home Assistant that is away.
        // The same on the pages that set Home Assistant up (the first start, the QR link): it is
        // not away, it was never there; the character has the page's own pose (`home_state`).
        let p = if p == Phase::Offline
            && (matches!(link, ha_ui::Link::Settling | ha_ui::Link::Lost)
                || config_page(&self.screen.get_page()))
        {
            Phase::Home
        } else {
            p
        };
        let prev = self.view.replace(p);
        if prev == Phase::Ringing && self.phase.get() != Phase::Ringing {
            // At once, not at the next second: the page after the alarm's has the plain ground.
            self.sunrise_over("ringing");
        }
        {
            let mut m = self.motion.borrow_mut();
            if m.loading_until.is_some() && p != Phase::Offline {
                // Home Assistant is there: the start-up is over.
                m.loading_until = None;
                Self::drop_loading_clip(&mut m);
                log::info!("start-up animation over: {}", p.name());
                if p == Phase::Home {
                    m.awake.wake(now);
                }
            }
            if p == Phase::Home && prev != Phase::Home && prev != Phase::Offline {
                // The end of a conversation, an announcement or a ringing timer.
                m.awake.wake(now);
            }
            if !matches!(p, Phase::Home | Phase::Offline) {
                // A conversation or a ringing timer needs the screen.
                m.awake.end_sleep();
            }
        }
        if !p.in_conversation() {
            self.end_exchange();
        }
        if p == Phase::Home && self.nod_pending.take() {
            self.nod_until.set(Some(now + NOD_FOR));
        }
        {
            let mut d = self.desk.borrow_mut();
            if p == Phase::Ringing {
                d.ringing_since.get_or_insert(now);
            } else {
                d.ringing_since = None;
            }
        }
        let loading = self.motion.borrow().loading_until.is_some();
        self.screen.set_starting(loading);
        self.screen.set_offline(p == Phase::Offline && !loading);
        let (screen, pose) = view(p);
        let pose = if loading { State::Idle } else { pose };
        let lang = self.locale.borrow().code.clone();
        let phrases = self.character.phrases(&lang);
        self.screen.set_phrase_idle(if p == Phase::Offline {
            &phrases.offline
        } else {
            &phrases.idle
        });
        self.screen.set_state(screen);
        self.update_night(now);
        self.set_pose(&self.screen, pose);
        self.refresh_ringing();
        self.refresh_home();
        let mode = self.motion_mode(p, pose, loading);
        self.motion.borrow_mut().seq.set_mode(mode, now);
        self.step();
    }

    /// An animation decoded here and now (the demos' fixed frames).
    pub(super) fn demo_clip(&self, name: &'static str) {
        let Some(a) = self.character.animation(name).cloned() else {
            return;
        };
        let t = Instant::now();
        match anim::load_sheet(&a, self.reduced_size(&a), self.character.background) {
            Ok(sheet) => {
                log::info!(
                    "animation sheet {}: {} frames, {:.1} MB of changes, decoded in {} ms",
                    a.file.display(),
                    sheet.frames.len(),
                    sheet.bytes() as f64 / 1048576.0,
                    t.elapsed().as_millis()
                );
                let mut m = self.motion.borrow_mut();
                m.seq.add(name, Timing::of(&a));
                m.clips
                    .insert(name, Arc::new(Clip::new(a, Arc::new(sheet))));
            }
            Err(e) => log::warn!("animation {name}: {e}"),
        }
    }

    /// What the character plays in phase `p` (its pose `pose`) with the page on screen.
    fn motion_mode(&self, p: Phase, pose: State, loading: bool) -> Mode {
        let night = self.desk.borrow().night_shown;
        if let Some(d) = &self.opts.demo {
            return d
                .frame
                .map_or(Mode::Still, |(clip, index)| Mode::Frame(clip, index));
        }
        if loading {
            return Mode::Loading;
        }
        match p {
            Phase::Home if night => Mode::Night,
            // Over its sunrise he wakes up with it.
            Phase::Ringing if self.sunrise.cut_out().is_some() => Mode::Rise,
            Phase::Home => {
                // The home's pose (a card's, or the moment's: idle on the settings and More
                // pages unless a job or the link asks), else the page's own animation.
                let l = self.home_look();
                *self.home_pose.borrow_mut() = l.clone();
                let page = self.screen.get_page();
                match l {
                    Look::Own(State::Idle) if SETTINGS_PAGES.contains(&page.as_str()) => {
                        Mode::Settings
                    }
                    Look::Own(State::Idle) if page.as_str() == "altro" => Mode::More,
                    // The first start's pages: at work on the laptop, as while the Home
                    // Assistant page checks.
                    Look::Own(State::Idle) if matches!(page.as_str(), "welcome" | "find-ha") => {
                        Mode::HaBusy
                    }
                    Look::Own(State::Idle) if page.as_str() == "ha" => {
                        if self.ha_page.borrow().busy {
                            Mode::HaBusy
                        } else {
                            Mode::Ha
                        }
                    }
                    l => self.look_mode(&l),
                }
            }
            // A card's pose stays while an announcement is said over it.
            Phase::Speaking if self.announcing.get() && self.card_look().is_some() => {
                self.card_look().map_or(Mode::Still, |l| self.look_mode(&l))
            }
            // Its own loop if the character has one (Alfred in the deck chair).
            Phase::Offline => self
                .character
                .animation("offline")
                .and_then(|a| anim::static_name(&a.name))
                .map_or(Mode::Still, Mode::Loop),
            _ => self
                .character
                .state_animation(pose)
                .and_then(|a| anim::static_name(&a.name))
                .map_or(Mode::Still, Mode::Loop),
        }
    }

    /// A page opened: the settings pages have their own animation (and sheet).
    pub(super) fn page_motion(&self) {
        let p = self.view.get();
        let loading = self.motion.borrow().loading_until.is_some();
        let mode = self.motion_mode(p, view(p).1, loading);
        self.motion.borrow_mut().seq.set_mode(mode, Instant::now());
        self.step();
    }

    /// Decodes the sheets of [`LAZY_CLIPS`] when the sequencer needs them (a settings page,
    /// the Home Assistant page, the lamp's cord), frees them once their last clip has played.
    pub(super) fn lazy_sheets(&self) {
        if self.opts.demo.is_some() || !self.opts.screen.animations {
            return;
        }
        let mut freed = false;
        let mut m = self.motion.borrow_mut();
        for (i, clips) in LAZY_CLIPS.into_iter().enumerate() {
            let want = m.seq.uses(clips);
            if want && !m.lazy[i].on {
                let anims: Vec<Animation> = clips
                    .iter()
                    .filter_map(|n| self.character.animation(n).cloned())
                    .collect();
                if !anims.is_empty() {
                    log::info!(event = "lazy_sheets", clip = clips[0], on = true; "animations {}…: decoding", clips[0]);
                    m.lazy[i].on = true;
                    m.lazy[i].incoming = Some(self.load_sheets(anims));
                }
            } else if !want && m.lazy[i].on {
                m.lazy[i] = Lazy::default();
                for n in clips {
                    m.clips.remove(n);
                    m.seq.remove(n);
                }
                freed = true;
                log::info!(event = "lazy_sheets", clip = clips[0], on = false; "animations {}…: freed", clips[0]);
            }
        }
        drop(m);
        if freed {
            give_back_memory();
        }
    }

    /// Seconds since the epoch; fixed in demo mode (the golden screenshots).
    pub(super) fn now(&self) -> f64 {
        if let Some(t) = self.time_for_tests.get() {
            return t;
        }
        if let Some(d) = &self.opts.demo {
            if d.evening {
                DEMO_NOW + DEMO_EVENING
            } else {
                DEMO_NOW
            }
        } else {
            now_unix()
        }
    }

    /// The phase on screen.
    pub fn phase(&self) -> Phase {
        self.view.get()
    }

    pub fn character_name(&self) -> String {
        self.character.name.clone()
    }

    /// The answer being spoken does not fit the conversation bar over Home Assistant's view.
    pub fn long_answer(&self) -> bool {
        self.desk.borrow().answer.chars().count() > BAR_ANSWER
    }

    /// The character's face: a square around the mouth of the idle pose (the swipe chip, the
    /// conversation bar).
    pub fn face(&self) -> Image {
        let c = &self.character;
        let (path, _) = c.pose(State::Idle);
        let m = c.mouth;
        let side = (m.width() * 2).max(64);
        let (w, h) = c.pose_size;
        let cx = (m.x0 + m.x1) / 2;
        let cy = m.y0;
        let x0 = cx.saturating_sub(side / 2).min(w.saturating_sub(side));
        let y0 = cy.saturating_sub(side / 2).min(h.saturating_sub(side));
        let crop = Crop {
            x0,
            y0,
            x1: (x0 + side).min(w),
            y1: (y0 + side).min(h),
        };
        load_pose(path, crop, c.background).unwrap_or_default()
    }

    /// The character's portrait for a round badge (the board's header): head and shoulders of
    /// the idle pose, from a little above the head down to the chest, so the circle cuts the
    /// shoulders as in a photo and not the neck.
    pub fn portrait(&self) -> Image {
        let c = &self.character;
        let (path, _) = c.pose(State::Idle);
        let m = c.mouth;
        let side = (m.width() * 3).max(96);
        let (w, h) = c.pose_size;
        let cx = (m.x0 + m.x1) / 2;
        // The mouth sits a little above the middle of the circle.
        let y_top = m.y0.saturating_sub(side * 2 / 5);
        let x0 = cx.saturating_sub(side / 2).min(w.saturating_sub(side));
        let y0 = y_top.min(h.saturating_sub(side));
        let crop = Crop {
            x0,
            y0,
            x1: (x0 + side).min(w),
            y1: (y0 + side).min(h),
        };
        load_pose(path, crop, c.background).unwrap_or_default()
    }

    /// The sheets of `anims` decoded in the background, for the size they have on the panel.
    pub(super) fn load_sheets(&self, anims: Vec<Animation>) -> std::sync::mpsc::Receiver<Clip> {
        let anims = anims
            .into_iter()
            .map(|a| {
                let shown = self.reduced_size(&a);
                (a, shown)
            })
            .collect();
        anim::load_in_background(anims, self.character.background)
    }

    /// The panel pixels of an animation's frames, where the layout is scaled (None: as they are).
    /// Those of a scene fitted to the stage are reduced with it (stage.rs); the others need no pose
    /// read to know.
    pub(super) fn reduced_size(&self, a: &Animation) -> Option<(u32, u32)> {
        if super::super::fit::scale() == 1.0 && !super::super::fit::resample() {
            return None;
        }
        let state = clip_state(&a.name)
            .or_else(|| state_named(&a.name))
            .unwrap_or(State::Idle);
        let (_, crop) = self.character.pose(state);
        let s = self.stage();
        let mut rect = stage::place(s, crop, None).rect(crop, a.rect);
        if rect.0 < 0.0 || rect.0 + rect.2 > s.width {
            let (crop, place, _) = self.place_of(state);
            rect = place.rect(crop, a.rect);
        }
        Some((
            super::super::fit::pixels(rect.2),
            super::super::fit::pixels(rect.3),
        ))
    }

    /// The animation's rect (pose pixels) on screen, scaled and placed like its pose.
    pub(super) fn frame_rect(&self, a: &Animation) -> (f32, f32, f32, f32) {
        let state = clip_state(&a.name).unwrap_or_else(|| match a.name.as_str() {
            // A card's pose on the home with its state's clip (`thinking`): that state's crop.
            name if self.view.get() == Phase::Home => state_named(name).unwrap_or(State::Idle),
            _ => view(self.view.get()).1,
        });
        let (crop, p, _) = self.place_of(state);
        p.rect(crop, a.rect)
    }

    /// Night mode now (the schedule) and whether its layout shows (the home, nobody awake);
    /// true when what is drawn must change.
    /// Decodes the night's animations a little before the night, frees them a little after it
    /// (once a minute).
    pub(super) fn night_sheets(&self) {
        if self.opts.demo.is_some() || !self.opts.screen.animations {
            return;
        }
        let (on, start, end) = self.desk.borrow().night;
        let t = now_unix() as i64;
        let fixed = self.hour_for_tests.get();
        let hour =
            |dt: i64| fixed.unwrap_or_else(|| local_hm(t + dt).0[..2].parse::<u32>().unwrap_or(0));
        let want = [-NIGHT_MARGIN_S, 0, NIGHT_MARGIN_S]
            .iter()
            .any(|dt| is_night(hour(*dt), on, start, end))
            || self.sunrise.at().is_some();
        let mut m = self.motion.borrow_mut();
        let have = NIGHT_CLIPS.iter().any(|n| m.clips.contains_key(n));
        if want && !have && m.incoming.is_none() {
            let anims: Vec<Animation> = NIGHT_CLIPS
                .iter()
                .filter_map(|n| self.character.animation(n).cloned())
                .collect();
            if !anims.is_empty() {
                log::info!(event = "night_sheets", on = true; "night animations: decoding");
                m.incoming = Some(self.load_sheets(anims));
            }
        } else if !want && have {
            for n in NIGHT_CLIPS {
                m.clips.remove(n);
                m.seq.remove(n);
            }
            drop(m);
            give_back_memory();
            log::info!(event = "night_sheets", on = false; "night animations freed");
        }
    }

    /// The start-up animation is over for good: its sheet goes (once its frame is off the
    /// screen the memory goes back too: [`give_back_memory`] at the next minute's tick).
    pub(super) fn drop_loading_clip(m: &mut Motion) {
        if m.clips.remove("loading").is_some() {
            m.seq.remove("loading");
            log::info!("start-up animation freed");
        }
    }
}

/// Screen state and pose of a phase.
/// How long a reflex's nod stays on the home.
const NOD_FOR: Duration = Duration::from_secs(3);

/// How long the satisfied pose stays after a job went well.
pub(super) const SATISFIED_FOR: Duration = Duration::from_secs(10);

/// The bow after the Home Assistant setup (the `done` clip): the satisfied pose comes after it.
pub(super) const BOW: Duration = Duration::from_secs(3);

/// What decides the home's pose besides idle.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct HomeMoment {
    pub(super) linking: bool,
    pub(super) working: bool,
    pub(super) satisfied: bool,
    pub(super) nod: bool,
}

/// The home's pose for the moment, the most lasting first: the link pages, a job under way, one
/// gone well, a reflex's nod; else idle.
pub(super) fn home_state_of(m: HomeMoment) -> State {
    if m.linking {
        State::Link
    } else if m.working {
        State::Working
    } else if m.satisfied {
        State::Satisfied
    } else if m.nod {
        State::Nod
    } else {
        State::Idle
    }
}

pub(super) fn view(p: Phase) -> (&'static str, State) {
    match p {
        Phase::Home => ("home", State::Idle),
        Phase::Offline => ("home", State::Offline),
        Phase::Ringing => ("ringing", State::TimerFinished),
        Phase::Listening => ("listening", State::Listening),
        Phase::Thinking => ("thinking", State::Thinking),
        Phase::Speaking => ("speaking", State::Speaking),
        Phase::Error => ("error", State::Error),
    }
}

/// Screen state (companion.slint) → pose, for the debug keys 1-5.
pub(super) fn character_state(screen: &str) -> State {
    match screen {
        "listening" => State::Listening,
        "thinking" => State::Thinking,
        "speaking" => State::Speaking,
        "error" => State::Error,
        "ringing" => State::TimerFinished,
        _ => State::Idle,
    }
}

/// A sheet decoded only while it is needed: being decoded, and whether it is wanted (its clips
/// are dropped when they come after it was no longer needed).
#[derive(Default)]
pub(super) struct Lazy {
    pub(super) incoming: Option<Receiver<Clip>>,
    pub(super) on: bool,
}

/// The animation side of the UI.
pub(super) struct Motion {
    pub(super) seq: Sequencer,
    pub(super) clips: HashMap<&'static str, Arc<Clip>>,
    pub(super) incoming: Option<Receiver<Clip>>,
    /// The sheets of [`LAZY_CLIPS`], in the same order.
    pub(super) lazy: [Lazy; 5],
    /// The sheet of the pose of Home Assistant's cards, being decoded.
    pub(super) pose_incoming: Option<Receiver<Clip>>,
    pub(super) playhead: Option<Playhead>,
    /// The picture a clip fades in over (`Show::Fade`): what was on screen when it started.
    pub(super) fade_from: Option<Vec<u8>>,
    pub(super) shown: Show,
    /// The sunrise the frame on the screen is cut out for.
    pub(super) lit: Option<f32>,
    pub(super) awake: Awake,
    pub(super) backlight: Backlight,
    /// Start-up: until when the loading animation may play (None = over).
    pub(super) loading_until: Option<Instant>,
    /// Frames presented and their CPU time, for the stats line.
    pub(super) presented: u64,
    pub(super) present_time: Duration,
}

/// The downloaded poses' pictures read so far, by name (None: not downloaded).
pub(super) type PosePictures = HashMap<String, Option<Image>>;

/// Settings → Advanced → Poses as the downloads' thread told it last.
#[derive(Debug, Default)]
pub(super) struct PoseView {
    /// The catalogue's poses of the character (None: not read yet), or why it could not be read.
    pub(super) catalogue: Option<Result<Vec<crate::poses::Pose>, String>>,
    /// The pose being downloaded.
    pub(super) busy: Option<String>,
    /// The last failure: (pose, why).
    pub(super) failed: Option<(String, String)>,
}

/// The night's animations: decoded from a little before the night to a little after it, freed
/// by day (their sheet is the largest).
pub(super) const NIGHT_CLIPS: [&str; 3] = ["fall_asleep", "sleeping", "wake_from_sleep"];

/// The settings pages' animations: decoded while a settings page is open (and until
/// `settings_out` has played), freed after.
const SETTINGS_CLIPS: [&str; 3] = ["settings_in", "settings_hold", "settings_out"];

/// The Home Assistant page's animations (the laptop): the same, with that page.
const HA_CLIPS: [&str; 6] = [
    "ha_in",
    "ha_hold",
    "ha_type_in",
    "ha_type",
    "ha_type_out",
    "ha_out",
];

/// The pull at the cord of the microphone's lamp: the same, from the switch to its end.
pub(super) const CORD_CLIPS: [&str; 1] = [anim::CORD];

/// The plug of the link pages: the same, with those pages.
const LINK_CLIPS: [&str; 3] = ["link_in", "link_hold", "link_out"];

/// A job gone well: the same, while it lasts (it comes after a bow: the time to decode it).
const SATISFIED_CLIPS: [&str; 3] = ["satisfied_in", "satisfied_hold", "satisfied_out"];

/// The sheets decoded only while they are needed ([`Sequencer::uses`]). The nod's (4 MB) is
/// kept: it comes at once after a reflex, often.
const LAZY_CLIPS: [&[&str]; 5] = [
    &SETTINGS_CLIPS,
    &HA_CLIPS,
    &CORD_CLIPS,
    &LINK_CLIPS,
    &SATISFIED_CLIPS,
];

/// The settings pages: Settings and the pages under it.
const SETTINGS_PAGES: [&str; 13] = [
    "settings",
    "voice",
    "volume",
    "widgets",
    "advanced",
    "language",
    "screen",
    "home-look",
    "panel",
    "update",
    UPDATING,
    "poses",
    room_lock_ui::PAGE,
];

/// One of [`LAZY_CLIPS`].
pub(super) fn lazy_clip(name: &str) -> bool {
    LAZY_CLIPS.iter().any(|g| g.contains(&name))
}

/// A page where the character has its own animation over idle (the settings pages, More, the
/// Home Assistant page): no card's pose there, and of the moment's only the link and a job
/// (`Ui::home_state`).
fn paged(page: &str) -> bool {
    SETTINGS_PAGES.contains(&page) || matches!(page, "altro" | "ha")
}

/// How long before and after the night hours its animations are kept.
const NIGHT_MARGIN_S: i64 = 10 * 60;

/// A pose drawn on `bg` at `alpha` (night): the same picture, darker, still opaque.
pub(super) fn dim(image: &Image, bg: Rgb, alpha: f32) -> Image {
    let Some(buf) = image.to_rgba8() else {
        return image.clone();
    };
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(buf.width(), buf.height());
    let mix = |c: u8, b: u8| (b as f32 + (c as f32 - b as f32) * alpha).round() as u8;
    for (o, p) in out.make_mut_slice().iter_mut().zip(buf.as_slice()) {
        *o = Rgba8Pixel {
            r: mix(p.r, bg.0),
            g: mix(p.g, bg.1),
            b: mix(p.b, bg.2),
            a: p.a,
        };
    }
    Image::from_rgba8(out)
}

/// The character at night without a pose of its own: its idle pose this bright on the
/// background.
pub const NIGHT_DIM: f32 = 0.18;

/// An answer longer than this leaves the bar over Home Assistant's view for Alfred's layout.
pub(crate) const BAR_ANSWER: usize = 70;

pub fn set_character<S: Screen>(app: &S, c: &Character, lang: &str) {
    let p = c.phrases(lang);
    app.set_character_name(&c.name);
    app.set_character_background(color(c.background));
    app.set_color_listening(color(c.color(State::Listening)));
    app.set_color_thinking(color(c.color(State::Thinking)));
    app.set_color_speaking(color(c.color(State::Speaking)));
    app.set_color_error(color(c.color(State::Error)));
    app.set_phrase_listening(&p.listening);
    app.set_phrase_thinking(&p.thinking);
    app.set_phrase_error(&p.error);
    app.set_phrase_idle(&p.idle);
}

/// The mouth's box on screen, scaled and placed like the idle pose.
pub fn set_mouth<S: Screen>(app: &S, c: &Character) {
    let (_, crop) = c.pose(State::Idle);
    let scale = app.get_character_height() / crop.height() as f32;
    let left = app.get_character_cx() - crop.width() as f32 * scale / 2.0;
    let top = app.get_character_top();
    app.set_mouth(
        left + (c.mouth.x0 - crop.x0) as f32 * scale,
        top + (c.mouth.y0 - crop.y0) as f32 * scale,
        c.mouth.width() as f32 * scale,
        c.mouth.height() as f32 * scale,
    );
}

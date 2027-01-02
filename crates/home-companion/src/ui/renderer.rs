// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Renderer selection (GPU first, software fallback, never a black screen) and the UI loop.
//!
//! - `gpu`: Slint's linuxkms backend with femtovg (EGL/GBM, page flipping). A Slint platform
//!   can be installed only once per process, so when the GPU path fails `home-companion` re-executes
//!   itself with `--renderer software` (env `HOME_COMPANION_RENDERER_FALLBACK=1`); this happens before
//!   the audio and the Wyoming server are opened.
//! - `software`: our fbdev platform rendering into RAM and copying the dirty rows to /dev/fb0.
//! - `headless`: the same platform with no framebuffer (CI, screenshots).
//! - `window`: winit + the software renderer (the simulator).
//!
//! On every backend a 20 ms `slint::Timer` drains the core's commands and the touch events.

use std::cell::Cell;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use slint::platform::software_renderer::MinimalSoftwareWindow;
use slint::{LogicalPosition, Timer, TimerMode};

use super::Screen;
use super::backlight::WakeSource;
use super::fit;
use super::platform_fb::{self, Framebuffer, Output, VtGuard};
use super::screen::{Ui, UiOptions};
use super::touch::{TouchEvent, TouchKind};

/// After a remote tap, how long before the next remote event is judged (what the tap opened is
/// on screen and known by then).
const REMOTE_TAP_GAP: Duration = Duration::from_millis(150);
use crate::core::{CoreEvent, UiCommand};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Gpu,
    Software,
    Window,
    Headless,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Gpu => "gpu",
            Kind::Software => "software",
            Kind::Window => "window",
            Kind::Headless => "headless",
        }
    }
}

fn can_dlopen(name: &str) -> bool {
    let c = std::ffi::CString::new(name).unwrap();
    // SAFETY: dlopen/dlclose of a system library by name; nothing is called in it.
    unsafe {
        let h = libc::dlopen(c.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if h.is_null() {
            return false;
        }
        libc::dlclose(h);
    }
    true
}

/// Why the GPU path is not usable here (None = try it).
pub fn gpu_unavailable() -> Option<String> {
    if !cfg!(feature = "gpu") {
        return Some("built without the gpu feature".into());
    }
    if let Err(e) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/dri/card0")
    {
        return Some(format!("/dev/dri/card0: {e}"));
    }
    for lib in ["libgbm.so.1", "libEGL.so.1"] {
        if !can_dlopen(lib) {
            return Some(format!(
                "{lib} cannot be loaded (LD_LIBRARY_PATH=/opt/mesa-freedreno/lib on the device)"
            ));
        }
    }
    None
}

/// `ui.renderer` → what runs. `auto`: GPU if usable, else the framebuffer, else a window.
pub fn choose(name: &str) -> Kind {
    match name {
        "gpu" => Kind::Gpu,
        "software" => Kind::Software,
        "window" => Kind::Window,
        "headless" => Kind::Headless,
        _ => match gpu_unavailable() {
            None => Kind::Gpu,
            Some(why) => {
                log::info!("renderer auto: no GPU ({why})");
                if cfg!(feature = "fbdev") && Path::new("/dev/fb0").exists() {
                    Kind::Software
                } else if cfg!(feature = "simulator")
                    && std::env::var_os("DISPLAY")
                        .or(std::env::var_os("WAYLAND_DISPLAY"))
                        .is_some()
                {
                    Kind::Window
                } else {
                    Kind::Headless
                }
            }
        },
    }
}

/// The panel's native size (width, height) from sysfs, for `rotation = auto`.
fn panel_size() -> Option<(u32, u32)> {
    if let Ok(dir) = std::fs::read_dir("/sys/class/drm") {
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with("card0-") {
                continue;
            }
            if let Ok(modes) = std::fs::read_to_string(e.path().join("modes")) {
                if let Some((w, h)) = modes.lines().next().and_then(|l| l.split_once('x')) {
                    if let (Ok(w), Ok(h)) = (
                        w.trim().parse(),
                        h.trim()
                            .trim_end_matches(|c: char| !c.is_ascii_digit())
                            .parse(),
                    ) {
                        return Some((w, h));
                    }
                }
            }
        }
    }
    let v = std::fs::read_to_string("/sys/class/graphics/fb0/virtual_size").ok()?;
    let (w, h) = v.trim().split_once(',')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// `ui.rotation` in degrees; `auto` = 270 on a portrait panel (the ThinkSmart View standing in
/// landscape, as on the device), else 0.
pub fn rotation(setting: &str, kind: Kind) -> u32 {
    match setting {
        "90" => 90,
        "180" => 180,
        "270" => 270,
        "0" => 0,
        _ => match kind {
            Kind::Gpu | Kind::Software => match panel_size() {
                Some((w, h)) if h > w => 270,
                _ => 0,
            },
            _ => 0,
        },
    }
}

/// Re-executes home-companion with the software renderer (the GPU path failed before anything else was
/// opened). Returns only if exec itself failed.
pub fn reexec_software(why: &str) -> String {
    log::warn!(event = "renderer_fallback", reason = why; "GPU renderer failed ({why}): restarting with the software renderer");
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return format!("current_exe: {e}"),
    };
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    let mut it = std::env::args_os().skip(1);
    while let Some(a) = it.next() {
        if a == "--renderer" {
            it.next();
            continue;
        }
        args.push(a);
    }
    args.push("--renderer".into());
    args.push("software".into());
    let err = std::process::Command::new(exe)
        .args(args)
        .env("HOME_COMPANION_RENDERER_FALLBACK", "1")
        .exec();
    format!("exec: {err}")
}

/// The window and whatever must live as long as it (console guard, fbdev loop).
pub struct Prepared<S: Screen> {
    pub screen: S,
    pub kind: Kind,
    pub rotation: u32,
    fb: Option<(Rc<MinimalSoftwareWindow>, Output)>,
    _vt: Option<VtGuard>,
}

impl<S: Screen> Prepared<S> {
    /// The tests draw by themselves.
    #[cfg(test)]
    pub fn take_output(&mut self) -> (Rc<MinimalSoftwareWindow>, Output) {
        self.fb.take().expect("a window of platform_fb.rs")
    }

    /// The window in logical pixels, what touches are in (the GPU path has the reference panel): on a
    /// small panel too the desk layout's, whatever is drawn ([`fit::touched`]).
    pub fn logical_size(&self) -> (f32, f32) {
        match &self.fb {
            Some((_, out)) => {
                let size = out.window_size();
                let fit = fit::fit(size.width, size.height);
                (fit.width, fit.height)
            }
            None => (fit::LAYOUT_W, fit::LAYOUT_H),
        }
    }
}

/// Software, headless: our platform, the `sw` build of the screen.
pub fn prepare_fb(
    kind: Kind,
    framebuffer: &Path,
    rotation: u32,
) -> Result<Prepared<super::sw::CompanionWindow>, String> {
    let size = (platform_fb::SCREEN_W, platform_fb::SCREEN_H);
    prepare_fb_sized(kind, framebuffer, rotation, size, "auto")
}

/// As `prepare_fb`; `headless` is the screen's size (landscape, pixels) without a framebuffer, `layout`
/// is `ui.layout`. The window starts with the desk layout: on a small panel the screen's controller
/// takes the small one as soon as there is something to show with it.
pub fn prepare_fb_sized(
    kind: Kind,
    framebuffer: &Path,
    rotation: u32,
    headless: (u32, u32),
    layout: &str,
) -> Result<Prepared<super::sw::CompanionWindow>, String> {
    let fb = if kind == Kind::Software {
        match Framebuffer::open(framebuffer) {
            Ok(f) => {
                log::info!("framebuffer: {}", f.info);
                Some(f)
            }
            Err(e) => {
                // Nothing to show on, but the satellite still works.
                log::error!("{e}: running headless");
                None
            }
        }
    } else {
        None
    };
    let rotation = if fb.is_some() { rotation } else { 0 };
    let vt = if fb.is_some() {
        VtGuard::enter()
            .map_err(|e| log::warn!("console left in text mode: {e}"))
            .ok()
    } else {
        None
    };
    let window = platform_fb::install()?;
    let out = Output::sized(fb, rotation, headless);
    let size = out.window_size();
    let fit = fit::fit(size.width, size.height);
    let small = match layout {
        "desk" => false,
        "small" => fit::may_be_small(size.width, size.height),
        _ => fit::choose(size.width, size.height),
    };
    fit::set_small_panel(small.then_some((size.width, size.height)));
    if small {
        let f = fit::fit_small(size.width, size.height);
        log::info!(
            event = "small_layout", width = f.width, height = f.height, scale = f.scale;
            "small layout {:.0}x{:.0} at scale {:.3}", f.width, f.height, f.scale
        );
    }
    if fit.scale != 1.0 {
        log::info!(
            "layout {:.0}x{:.0} at scale {:.3} on {}x{}",
            fit.width,
            fit.height,
            fit.scale,
            size.width,
            size.height
        );
    }
    window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
        scale_factor: fit.scale,
    });
    window.set_size(size);
    let screen =
        <super::sw::CompanionWindow as Screen>::create().map_err(|e| format!("window: {e}"))?;
    fit::set_layout_width(fit.width);
    screen.set_screen_size(fit.width, fit.height);
    fit::set_scale(fit.scale);
    screen.set_scale(fit.scale);
    Ok(Prepared {
        screen,
        kind,
        rotation,
        fb: Some((window, out)),
        _vt: vt,
    })
}

/// The simulator's window (winit, software renderer).
pub fn prepare_window() -> Result<Prepared<super::sw::CompanionWindow>, String> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()
        .map_err(|e| format!("winit backend (software renderer): {e}"))?;
    let screen =
        <super::sw::CompanionWindow as Screen>::create().map_err(|e| format!("window: {e}"))?;
    Ok(Prepared {
        screen,
        kind: Kind::Window,
        rotation: 0,
        fb: None,
        _vt: None,
    })
}

/// The GPU path. Err = fall back (re-exec) with the reason.
#[cfg(feature = "gpu")]
pub fn prepare_gpu(rotation: u32) -> Result<Prepared<super::gpu::CompanionWindow>, String> {
    if let Some(why) = gpu_unavailable() {
        return Err(why);
    }
    let vt = VtGuard::enter()
        .map_err(|e| log::warn!("console left in text mode: {e}"))
        .ok();
    slint::BackendSelector::new()
        .backend_name("linuxkms".into())
        .renderer_name("femtovg".into())
        .select()
        .map_err(|e| format!("linuxkms + femtovg: {e}"))?;
    let screen = <super::gpu::CompanionWindow as Screen>::create()
        .map_err(|e| format!("linuxkms + femtovg window: {e}"))?;
    slint::ComponentHandle::global::<super::gpu::Motion>(&screen).set_every_frame(true);
    let size = screen.window().size();
    log::info!(
        "gpu output {}x{} (rotation {rotation})",
        size.width,
        size.height
    );
    Ok(Prepared {
        screen,
        kind: Kind::Gpu,
        rotation,
        fb: None,
        _vt: vt,
    })
}

/// Applies the core's pending commands; false once the core has stopped (it held the only
/// sender, so the channel is closed when its thread ends).
fn drain_commands(commands: &Receiver<UiCommand>, mut apply: impl FnMut(UiCommand)) -> bool {
    loop {
        match commands.try_recv() {
            Ok(cmd) => apply(cmd),
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => return false,
        }
    }
}

/// What the UI loop needs besides the screen.
pub struct UiContext {
    pub character: Rc<character::Character>,
    pub opts: UiOptions,
    pub core: Sender<CoreEvent>,
    pub commands: Receiver<UiCommand>,
    pub touch: Option<Receiver<TouchEvent>>,
    /// Volume keys and the accelerometer (sensors.rs).
    pub wake: Option<Receiver<WakeSource>>,
    /// The weather thread (crate::ha): `None` = no real data.
    pub weather: Option<Receiver<Option<crate::ha::weather::Weather>>>,
    /// Home Assistant's cards and lists thread (crate::ha::hub): what it says, what the screen
    /// tells it, and the lists chosen at first.
    pub hub: Option<(
        Receiver<crate::ha::hub::HubMsg>,
        std::sync::mpsc::Sender<crate::ha::hub::HubCmd>,
        Vec<String>,
    )>,
    /// The setup of Home Assistant (crate::ha::setup): Settings → Home Assistant.
    pub ha_setup: Option<crate::ha::setup::Setup>,
    /// Home Assistant's cameras, for the cards that have one.
    pub cameras: Option<crate::ha::still::Cameras>,
    /// Whether Home Assistant is connected to the satellite.
    pub presence: crate::ha::presence::Presence,
    pub fps: u32,
    pub exit_after: Option<f64>,
    pub screenshot: Option<PathBuf>,
    pub stop_requested: fn() -> bool,
    /// "Casa", Home Assistant's frontend (`[web]`, None = off).
    pub web: Option<super::webview::WebOptions>,
}

/// Runs the screen until quit (signal, `--exit-after`, window closed).
pub fn run<S: Screen>(p: Prepared<S>, ctx: UiContext) -> Result<(), String> {
    let Prepared {
        screen,
        kind,
        rotation,
        fb,
        _vt,
    } = p;
    let ui = Ui::new(screen, ctx.character.clone(), ctx.opts, ctx.core.clone())?;
    // The remote screen (crate::panel::remote): its frames read from the display's buffer (GPU
    // only: crate::ui::capture says why), its touches back into this loop as the panel's own.
    let remote_queue = super::remote_input::TouchQueue::default();
    let capture = if kind == Kind::Gpu {
        super::capture::Capture::new(rotation, || {
            super::capture::drm::Drm::open().map(|d| Box::new(d) as Box<dyn super::capture::Source>)
        })
    } else {
        super::capture::Capture::unavailable("renderer")
    };
    ui.set_remote_io(capture, remote_queue.clone());
    // The Home Assistant button opens "Casa" instead of telling the core.
    let casa = ctx.web.map(|mut w| {
        w.gpu = kind == Kind::Gpu;
        let casa = super::webview::Casa::new(ui.clone(), w);
        let c = Rc::downgrade(&casa);
        let u = Rc::downgrade(&ui);
        ui.screen.on_home_assistant_clicked(move || {
            if u.upgrade()
                .is_some_and(|u| u.link_instead_of_home_assistant())
            {
                return;
            }
            if let Some(c) = c.upgrade() {
                c.open();
            }
        });
        casa
    });
    let quit = Rc::new(Cell::new(false));
    let start = Instant::now();

    let drain = Timer::default();
    {
        let (ui, quit, casa) = (ui.clone(), quit.clone(), casa.clone());
        let (commands, touch, wake) = (ctx.commands, ctx.touch, ctx.wake);
        let weather = ctx.weather;
        let hub = ctx.hub.map(|(rx, tx, lists)| {
            ui.set_hub(tx, lists);
            rx
        });
        ui.set_presence(ctx.presence);
        if let Some(s) = ctx.ha_setup {
            ui.set_ha_setup(s);
        }
        if let Some(c) = ctx.cameras {
            ui.set_cameras(c);
        }
        let (exit_after, screenshot, stop) =
            (ctx.exit_after, ctx.screenshot.clone(), ctx.stop_requested);
        let pressed = Cell::new(false);
        // The real finger and the remote's touches (remote_input.rs: the finger wins, Stop on the
        // sign goes nowhere else, each source its own press).
        let arbiter = std::cell::RefCell::new(super::remote_input::Arbiter::default());
        let remote_gap: Cell<Option<Instant>> = Cell::new(None);
        drain.start(TimerMode::Repeated, Duration::from_millis(20), move || {
            let core_running = drain_commands(&commands, |cmd| ui.apply(cmd));
            ui.poll_mirror();
            let now = Instant::now();
            // What to dispatch, and whether it is the remote's.
            let mut outs = Vec::new();
            {
                let mut arb = arbiter.borrow_mut();
                if let Some(t) = &touch {
                    for mut ev in t.try_iter() {
                        (ev.x, ev.y) = fit::touched(ev.x, ev.y);
                        ui.remote_real_touch();
                        let on_sign = ev.kind == TouchKind::Down && ui.remote_sign_hit(ev.x, ev.y);
                        outs.extend(arb.real(ev, on_sign, now).into_iter().map(|o| (o, false)));
                    }
                }
                // One remote tap per round at most, and none for REMOTE_TAP_GAP after it: what
                // the tap opens (a page, a dialog) is on screen and known to `remote_accepts`
                // before the next remote event is judged, so a batch cannot tap through a
                // private page that its own first tap opened. The rest waits in the channel.
                // A remote press whose Up was lost goes; the next click is then a whole one.
                outs.extend(arb.release_stale(now).into_iter().map(|o| (o, true)));
                // A round ends at whatever lifts a press, the arbiter's own release included.
                if remote_gap.get().is_none_or(|t| now >= t) {
                    let (got, tapped) = arb.remote_round(
                        || {
                            // Checked now, not when it was sent: the session may have ended
                            // meanwhile or the screen gone private.
                            // A press that starts on the sign is nobody's: the sign's Stop
                            // is for the room, and under it may be Home Assistant's view.
                            remote_queue.pop().map(|(epoch, ev)| {
                                let on_sign =
                                    ev.kind == TouchKind::Down && ui.remote_sign_hit(ev.x, ev.y);
                                (ev, ui.remote_accepts(epoch) && !on_sign)
                            })
                        },
                        now,
                    );
                    outs.extend(got.into_iter().map(|o| (o, true)));
                    if tapped {
                        remote_gap.set(Some(now + REMOTE_TAP_GAP));
                    }
                }
                if !ui.remote_on_now() {
                    outs.extend(arb.idle().into_iter().map(|o| (o, true)));
                }
            }
            for (out, remote) in outs {
                let ev = match out {
                    super::remote_input::Out::EndSession => {
                        ui.remote_end(crate::panel::remote::End::Screen);
                        continue;
                    }
                    super::remote_input::Out::Touch(ev) => ev,
                };
                if ev.kind == TouchKind::Down {
                    ui.press_starts(remote);
                    ui.wake(WakeSource::Touch);
                }
                if casa.as_ref().is_some_and(|c| c.touch(&ev)) {
                    continue;
                }
                let position = LogicalPosition::new(ev.x, ev.y);
                let button = slint::platform::PointerEventButton::Left;
                let e = match ev.kind {
                    TouchKind::Down => {
                        pressed.set(true);
                        ui.screen.window().dispatch_event(
                            slint::platform::WindowEvent::PointerMoved { position },
                        );
                        slint::platform::WindowEvent::PointerPressed { position, button }
                    }
                    TouchKind::Move => slint::platform::WindowEvent::PointerMoved { position },
                    TouchKind::Up if pressed.replace(false) => {
                        slint::platform::WindowEvent::PointerReleased { position, button }
                    }
                    TouchKind::Up => continue,
                };
                ui.screen.window().dispatch_event(e);
            }
            if let Some(w) = &wake {
                while let Ok(why) = w.try_recv() {
                    ui.wake(why);
                }
            }
            // After the wake events: the pair's own key presses never wake what it put to sleep.
            if super::backlight::take_sleep_request() {
                ui.sleep();
            }
            if let Some(w) = &weather {
                // Only the latest matters.
                if let Some(last) = w.try_iter().last() {
                    ui.set_weather(last);
                }
            }
            if let Some(h) = &hub {
                while let Ok(m) = h.try_recv() {
                    ui.apply_hub(m);
                }
            }
            if crate::signals::take_wake() {
                log::info!("SIGUSR1: waking the screen");
                ui.wake(WakeSource::Signal);
            }
            if crate::signals::take_shot() {
                log::info!("SIGUSR2: a screenshot");
                ui.request_screenshot();
            }
            ui.poll();
            // Whatever changed the page or a dialog in this round (touches, commands, the
            // panel's requests): the capture knows before the next frame is drawn.
            ui.sync_remote();
            let expired = exit_after.is_some_and(|s| start.elapsed().as_secs_f64() >= s);
            if (expired || stop() || !core_running) && !quit.get() {
                if !core_running {
                    // An audio error, for one, stops the core but not the screen: without this
                    // the process lives on without voice and systemd never restarts it.
                    log::warn!(event = "core_gone"; "the core stopped: closing the screen too");
                }
                if let Some(path) = &screenshot {
                    if let Err(e) = ui.save_png(path) {
                        log::error!("screenshot {}: {e}", path.display());
                    }
                }
                quit.set(true);
                let _ = slint::quit_event_loop();
            }
        });
    }
    let clock = Timer::default();
    {
        let ui = ui.clone();
        let last = Cell::new(Instant::now());
        clock.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            ui.tick_clock();
            if last.get().elapsed() >= Duration::from_secs(60) {
                last.set(Instant::now());
                let (frames, cpu) = ui.take_frame_stats();
                log::info!(
                    event = "screen_stats",
                    frames = frames,
                    frame_cpu_ms = if frames > 0 { cpu.as_secs_f64() * 1e3 / frames as f64 } else { 0.0 },
                    backlight = ui.backlight_level().map_or(-1, |l| l as i64);
                    "screen: {frames} animation frames in the last minute"
                );
            }
        });
    }
    // No rendering notifier on the GPU path: with one, Slint 1.18's femtovg renderer sizes the
    // canvas from the window instead of the rotated surface, and a rotated screen (270 on the
    // ThinkSmart View) is drawn shifted off the panel.

    log::info!(event = "renderer", renderer = kind.name(); "renderer {}", kind.name());
    let r = match fb {
        Some((window, mut out)) => {
            platform_fb::run(&window, &mut out, &quit, ctx.fps.max(15));
            Ok(())
        }
        None => ui.screen.run().map_err(|e| format!("event loop: {e}")),
    };
    ui.on_exit();
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::screen::save_png;
    use std::sync::mpsc;

    #[test]
    fn drain_reports_the_core_running_while_it_holds_the_sender() {
        let (tx, rx) = mpsc::channel();
        tx.send(UiCommand::VolumeNow(40)).unwrap();
        tx.send(UiCommand::VolumeNow(60)).unwrap();
        let mut got = Vec::new();
        assert!(drain_commands(&rx, |c| got.push(c)));
        assert_eq!(got.len(), 2);
        assert!(drain_commands(&rx, |_| panic!("nothing is pending")));
    }

    #[test]
    fn drain_applies_the_last_commands_then_reports_the_core_gone() {
        // The core's thread ended (an audio error): its sender is dropped.
        let (tx, rx) = mpsc::channel();
        tx.send(UiCommand::VolumeNow(40)).unwrap();
        drop(tx);
        let mut got = 0;
        assert!(!drain_commands(&rx, |_| got += 1));
        assert_eq!(got, 1);
    }

    fn read_png(path: &Path) -> (u32, u32, Vec<u8>) {
        let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        let mut png = png::Decoder::new(file).read_info().unwrap();
        let mut data = vec![0; png.output_buffer_size().unwrap()];
        let info = png.next_frame(&mut data).unwrap();
        (info.width, info.height, data)
    }

    /// The screenshot (SIGUSR2) of a panel mounted turned, between two frames of the software
    /// renderer: `size` is the landscape screen's.
    fn shot_on_a_turned_panel(size: (u32, u32), rotation: u32) {
        let dir = std::env::temp_dir().join(format!(
            "home-companion-turned-shot-{rotation}-{}",
            std::process::id()
        ));
        let mut p = prepare_fb_sized(Kind::Headless, Path::new(""), 0, size, "auto").unwrap();
        // Without a framebuffer nothing is turned: the buffer of a panel that is.
        let (window, _) = p.fb.take().unwrap();
        let mut out = Output::sized(None, rotation, size);
        assert_eq!(out.window_size(), window.size());
        slint::platform::update_timers_and_animations();

        // What the picture must be: the same scene before anything was drawn turned.
        save_png(&p.screen, &dir.join("upright.png")).unwrap();
        platform_fb::draw(&window, &mut out);
        let frame = out.back().to_vec();
        assert!(frame.iter().any(|p| *p != platform_fb::Bgrx::BLACK));
        save_png(&p.screen, &dir.join("shot.png")).unwrap();
        let shot = read_png(&dir.join("shot.png"));
        assert_eq!((shot.0, shot.1), size);
        assert!(shot == read_png(&dir.join("upright.png")), "not upright");

        // The next frame is whole and turned as before.
        out.back().fill(platform_fb::Bgrx::BLACK);
        window.request_redraw();
        platform_fb::draw(&window, &mut out);
        assert!(out.back() == frame, "the frame after the screenshot");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_screenshot_on_a_5_inch_panel_mounted_at_90_degrees() {
        shot_on_a_turned_panel((960, 480), 90);
    }

    #[test]
    fn a_screenshot_on_the_reference_panel_without_the_gpu() {
        shot_on_a_turned_panel((1280, 800), 270);
    }

    #[test]
    fn a_screenshot_that_panics_is_an_error_and_the_screen_goes_on() {
        use slint::platform::software_renderer::RenderingRotation;
        let size = (960, 480);
        let mut p = prepare_fb_sized(Kind::Headless, Path::new(""), 0, size, "auto").unwrap();
        let (window, _) = p.fb.take().unwrap();
        let mut out = Output::sized(None, 90, size);
        platform_fb::draw(&window, &mut out);
        let frame = out.back().to_vec();
        // The renderer left turned: Slint's snapshot panics.
        window.request_redraw();
        window.draw_if_needed(|r| r.set_rendering_rotation(RenderingRotation::Rotate90));
        let path = std::env::temp_dir().join(format!(
            "home-companion-failed-shot-{}.png",
            std::process::id()
        ));
        let e = save_png(&p.screen, &path).unwrap_err();
        assert!(e.contains("panicked"), "{e}");
        assert!(!path.exists());
        out.back().fill(platform_fb::Bgrx::BLACK);
        window.request_redraw();
        platform_fb::draw(&window, &mut out);
        assert!(out.back() == frame, "the frame after the failed screenshot");
    }
}

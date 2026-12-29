// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The touch screen without libinput: a thread reads the evdev device (multi-touch slot 0 or
//! the single-touch axes), turns it into press/move/release in the landscape screen's
//! coordinates (the same rotation as the picture) and the UI thread hands them to Slint with
//! `Window::dispatch_event`. Works with every renderer (our fbdev platform has no input of
//! its own, and Slint's linuxkms backend is built without libinput: the device image has no
//! libinput).

use std::io::Read;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use webview_proto::evdev::*;
pub use webview_proto::evdev::{find_device, map};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TouchKind {
    Down,
    Move,
    Up,
}

/// A touch in the landscape screen's logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchEvent {
    pub kind: TouchKind,
    pub x: f32,
    pub y: f32,
}

/// Starts the reader thread; `size` is the window in logical pixels. Returns the device used.
pub fn spawn(
    path: &Path,
    rotation: u32,
    size: (f32, f32),
    tx: Sender<TouchEvent>,
    wake: impl Fn() + Send + 'static,
) -> Result<PathBuf, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let fd = file.as_raw_fd();
    let mt = has_abs(fd, ABS_MT_POSITION_X);
    let (cx, cy) = if mt {
        (ABS_MT_POSITION_X, ABS_MT_POSITION_Y)
    } else {
        (ABS_X, ABS_Y)
    };
    let (ix, iy) = match (abs_info(fd, cx), abs_info(fd, cy)) {
        (Some(x), Some(y)) => (x, y),
        _ => return Err(format!("{}: no absolute position axes", path.display())),
    };
    log::info!(
        "touch: {} ({}), x {}..{}, y {}..{}, rotation {rotation}",
        path.display(),
        if mt { "multi-touch" } else { "single-touch" },
        ix.minimum,
        ix.maximum,
        iy.minimum,
        iy.maximum
    );
    let p = path.to_path_buf();
    std::thread::Builder::new()
        .name("touch".into())
        .spawn(move || {
            let (mut x, mut y) = (ix.value, iy.value);
            let (mut down, mut was_down, mut slot) = (false, false, 0);
            let mut moved = false;
            let mut buf = [0u8; 24 * 64];
            loop {
                let n = match file.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                for ev in buf[..n].chunks_exact(24) {
                    let kind = u16::from_ne_bytes([ev[16], ev[17]]);
                    let code = u16::from_ne_bytes([ev[18], ev[19]]);
                    let value = i32::from_ne_bytes([ev[20], ev[21], ev[22], ev[23]]);
                    match (kind, code) {
                        (EV_ABS, ABS_MT_SLOT) => slot = value,
                        (EV_ABS, c) if c == cx && slot == 0 => {
                            x = value;
                            moved = true;
                        }
                        (EV_ABS, c) if c == cy && slot == 0 => {
                            y = value;
                            moved = true;
                        }
                        (EV_ABS, ABS_MT_TRACKING_ID) if slot == 0 => down = value >= 0,
                        (EV_KEY, BTN_TOUCH) => down = value != 0,
                        (EV_SYN, SYN_REPORT) => {
                            let u = (x - ix.minimum) as f32 / (ix.maximum - ix.minimum) as f32;
                            let v = (y - iy.minimum) as f32 / (iy.maximum - iy.minimum) as f32;
                            let (lx, ly) = map(u, v, rotation, size.0, size.1);
                            let kind = match (was_down, down) {
                                (false, true) => Some(TouchKind::Down),
                                (true, false) => Some(TouchKind::Up),
                                (true, true) if moved => Some(TouchKind::Move),
                                _ => None,
                            };
                            was_down = down;
                            moved = false;
                            if let Some(kind) = kind {
                                if tx.send(TouchEvent { kind, x: lx, y: ly }).is_err() {
                                    return;
                                }
                                wake();
                            }
                        }
                        _ => {}
                    }
                }
            }
            log::warn!("touch: {} closed", p.display());
        })
        .map_err(|e| format!("touch thread: {e}"))?;
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotations_map_the_corners() {
        // The panel's top-left corner, turned 90 degrees clockwise, is the screen's bottom-left.
        assert_eq!(map(0.0, 0.0, 90, 1280.0, 800.0), (0.0, 800.0));
        assert_eq!(map(1.0, 0.0, 90, 1280.0, 800.0), (0.0, 0.0));
        assert_eq!(map(0.0, 1.0, 270, 1280.0, 800.0), (0.0, 0.0));
        assert_eq!(map(0.5, 0.5, 180, 1280.0, 800.0), (640.0, 400.0));
        assert_eq!(map(0.25, 0.75, 0, 1280.0, 800.0), (320.0, 600.0));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The touch panel as the kernel tells it (evdev), without libinput: what the body's reader and
//! the test viewer's have in common.

use std::os::fd::AsRawFd;
use std::path::PathBuf;

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_ABS: u16 = 3;
pub const SYN_REPORT: u16 = 0;
pub const BTN_TOUCH: u16 = 0x14a;
pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;
pub const ABS_MT_SLOT: u16 = 0x2f;
pub const ABS_MT_POSITION_X: u16 = 0x35;
pub const ABS_MT_POSITION_Y: u16 = 0x36;
pub const ABS_MT_TRACKING_ID: u16 = 0x39;

const fn ioc_read(nr: u64, size: u64) -> u64 {
    (2 << 30) | (size << 16) | ((b'E' as u64) << 8) | nr
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct AbsInfo {
    pub value: i32,
    pub minimum: i32,
    pub maximum: i32,
    pub fuzz: i32,
    pub flat: i32,
    pub resolution: i32,
}

/// An axis: its value and range, None if it has none.
pub fn abs_info(fd: i32, code: u16) -> Option<AbsInfo> {
    let mut info = AbsInfo::default();
    let req = ioc_read(0x40 + code as u64, std::mem::size_of::<AbsInfo>() as u64);
    // SAFETY: EVIOCGABS writes one input_absinfo into the struct passed.
    let r = unsafe { libc::ioctl(fd, req as _, &mut info) };
    (r == 0 && info.maximum > info.minimum).then_some(info)
}

pub fn has_abs(fd: i32, code: u16) -> bool {
    let mut bits = [0u8; 8];
    let req = ioc_read(0x20 + EV_ABS as u64, bits.len() as u64);
    // SAFETY: EVIOCGBIT writes at most `bits.len()` bytes.
    let r = unsafe { libc::ioctl(fd, req as _, bits.as_mut_ptr()) };
    r >= 0 && bits[(code / 8) as usize] & (1 << (code % 8)) != 0
}

/// The first `/dev/input/event*` with multi-touch position axes.
pub fn find_device() -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir("/dev/input")
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("event"))
        })
        .collect();
    v.sort();
    v.into_iter()
        .find(|p| std::fs::File::open(p).is_ok_and(|f| has_abs(f.as_raw_fd(), ABS_MT_POSITION_X)))
}

/// Normalized panel coordinates (0..1) → landscape logical pixels, for a picture turned by
/// `rotation` degrees clockwise onto the panel.
pub fn map(u: f32, v: f32, rotation: u32, w: f32, h: f32) -> (f32, f32) {
    let (u, v) = (u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    match rotation {
        90 => (v * w, (1.0 - u) * h),
        180 => ((1.0 - u) * w, (1.0 - v) * h),
        270 => ((1.0 - v) * w, u * h),
        _ => (u * w, v * h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers() {
        // EVIOCGABS(ABS_MT_POSITION_X) and EVIOCGBIT(EV_ABS, 8) as in <linux/input.h>.
        assert_eq!(ioc_read(0x40 + 0x35, 24), 0x80184575);
        assert_eq!(ioc_read(0x20 + 3, 8), 0x80084523);
    }
}

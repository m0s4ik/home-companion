// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! One still picture of one of Home Assistant's cameras (`GET /api/camera_proxy/<entity>`), for the
//! cards with `camera:` ([`super::events`]) and their page. The idea is TECHO5's (docs/credits.md).
//!
//! The device's token goes to the configured Home Assistant only: the entity id is checked before it
//! goes into the path, and a redirect is a refusal (nothing here follows one). Home Assistant makes a
//! picture smaller only when it is asked for a width **and** a height, and only for a JPEG; a camera
//! may still send all it has, so what comes is measured before it is decoded: 8 megapixels are 33 MB
//! in memory, a tenth of what the smallest device has free. Nothing of a picture is written or logged.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use super::auth::{self, Auth, TokenError};

/// Home Assistant itself waits this long for a camera.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// The longest answer read: a full HD JPEG of the best quality is under 2 MB.
pub const MAX_BYTES: usize = 3 << 20;
/// The largest picture decoded: full HD, its height a multiple of 16 as the encoders make it.
pub const MAX_PIXELS: u64 = 1920 * 1088;

/// Why there is no picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoStill {
    /// The token was refused: asked again every second, it would get this device's address banned
    /// (Home Assistant's `ip_ban_enabled`).
    Refused,
    /// No answer, an error, or not a picture we take: it may come back.
    Away(String),
}

impl std::fmt::Display for NoStill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoStill::Refused => f.write_str("Home Assistant refused the token"),
            NoStill::Away(why) => f.write_str(why),
        }
    }
}

/// A camera's entity id, safe in a path: `camera.` and lowercase letters, digits, `_`.
pub fn is_camera(id: &str) -> bool {
    id.len() <= 255
        && id.strip_prefix("camera.").is_some_and(|o| {
            !o.is_empty()
                && o.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// The configured Home Assistant and the device's token for it.
#[derive(Debug, Clone)]
pub struct Cameras {
    pub url: String,
    pub auth: Arc<Auth>,
}

impl Cameras {
    /// The camera's picture now, as it is sent, about `width` x `height` (Home Assistant gives the
    /// nearest size above). `stop` is looked at while waiting for it.
    pub fn still(
        &self,
        camera: &str,
        (width, height): (u32, u32),
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, NoStill> {
        if !is_camera(camera) {
            return Err(NoStill::Away("not a camera".into()));
        }
        let token = self.auth.access_token().map_err(|e| match e {
            TokenError::Unreachable(e) => NoStill::Away(e),
            TokenError::Missing(_) | TokenError::Refused(_) => NoStill::Refused,
        })?;
        let path = format!("/api/camera_proxy/{camera}?width={width}&height={height}");
        match auth::http_within(&self.url, &path, &token, MAX_BYTES, TIMEOUT, stop) {
            Ok((200, body)) => Ok(body),
            Ok((401 | 403, _)) => Err(NoStill::Refused),
            Ok((status, _)) => Err(NoStill::Away(format!("HTTP {status}"))),
            Err(e) => Err(NoStill::Away(e.to_string())),
        }
    }
}

/// A still decoded into `rgba` (its memory used again from one to the next), and its size: a JPEG or
/// a PNG of [`MAX_PIXELS`] at most, its size read from its header first.
pub fn decode(still: &[u8], rgba: &mut Vec<u8>) -> Result<(u32, u32), String> {
    use image::{ColorType, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
    let reader = ImageReader::new(Cursor::new(still))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if !matches!(reader.format(), Some(ImageFormat::Jpeg | ImageFormat::Png)) {
        return Err("neither a JPEG nor a PNG".into());
    }
    let decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(format!("{w}x{h}: too large to decode here"));
    }
    let pixels = w as usize * h as usize;
    // As it comes, then made RGBA in the same place: not two whole pictures at a time.
    let bytes = match decoder.color_type() {
        ColorType::L8 => 1,
        ColorType::Rgb8 => 3,
        ColorType::Rgba8 => 4,
        _ => {
            let whole = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
            *rgba = whole.into_rgba8().into_raw();
            return Ok((w, h));
        }
    };
    rgba.resize(pixels * 4, 0);
    decoder
        .read_image(&mut rgba[..pixels * bytes])
        .map_err(|e| e.to_string())?;
    if bytes < 4 {
        // From the last pixel: each one's place is not before where it is read.
        for i in (0..pixels).rev() {
            let at = i * bytes;
            let (r, g, b) = match bytes {
                1 => (rgba[at], rgba[at], rgba[at]),
                _ => (rgba[at], rgba[at + 1], rgba[at + 2]),
            };
            rgba[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    Ok((w, h))
}

#[cfg(test)]
pub(crate) mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The view's configuration, its addresses and the login handed to the page.

use super::*;

/// `[web]` in the configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WebCfg {
    /// The "Home Assistant" button opens "Casa" (false: the button does nothing yet). Without
    /// `[home_assistant] url` it waits for the address the first start finds (the body starts
    /// again then, and the helper with it).
    pub enabled: bool,
    /// The page the helper shows, as a path on `[home_assistant] url`, e.g. "/lovelace/0"
    /// (see [`page_url`]). The body does not load it itself (the helper starts with it,
    /// `--url`, from `home-companion web-url`); `home-companion web-login` logs in with `[home_assistant] url` and
    /// `token_file`.
    pub path: String,
    /// Device scale of the page (1.25: Home Assistant's touch layout on the 1280x800 panel).
    pub scale: f32,
    /// The helper's socket.
    pub socket: String,
    /// CPU governor while "Casa" is visible ("" = leave it alone).
    pub governor: String,
    /// Freeze the helper's cgroup after this long hidden (0 = never).
    pub freeze_after_seconds: f32,
    /// Back home after this long without a touch on "Casa" (0 = never, the default: the page can
    /// stay up as a wall dashboard).
    pub idle_return_seconds: f32,
    /// A swipe up from the bottom edge goes home (like a phone's home gesture), with a thin
    /// home indicator bar at the bottom.
    pub edge_swipe: bool,
    /// The round home button and the home indicator bar show up with a touch and fade out
    /// this long after the last one (and for this long when the view opens); 0 = always shown.
    pub home_button_seconds: f32,
    /// Path prefixes of views that are heavy for the device (WebGL, live video, endless
    /// animations): a warning before they open, e.g. ["/dashboard-3d"].
    pub heavy_views: Vec<String>,
    /// Load the dashboard when the helper starts (true, the default: the first opening is
    /// immediate, ~400 MB stay in use), or only when the view first opens (false: ~11 s then;
    /// the helper waits on a tiny page of Home Assistant's own origin, `/robots.txt`, its login
    /// script is set for that origin). Hidden, WebKit draws nothing and the page never finishes:
    /// the preload "shows" the page to the helper (its frames are not put on the screen) until it
    /// is ready, at most [`WARM_MAX`].
    pub preload: bool,
}

/// Pauses the page's endless animations while they are off the screen (offscreen.js).
pub(super) const OFFSCREEN_JS: &str = include_str!("offscreen.js");

/// A script as a `javascript:` URL for the helper's `load` (comment lines dropped, the rest
/// percent-encoded): it runs in the page as it is, nothing is navigated.
pub fn javascript_url(src: &str) -> String {
    let mut out = String::from("javascript:");
    for line in src.lines().filter(|l| !l.trim_start().starts_with("//")) {
        for b in line.trim().bytes().chain(std::iter::once(b'\n')) {
            if b.is_ascii_alphanumeric() || b"(){}[];,.:=+!'|<>/*&_-?$".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out.push_str("void%200");
    out
}

/// The preload drawn off the screen at most this long (a page that never gets ready).
pub const WARM_MAX: Duration = Duration::from_secs(120);

/// The tiny page of Home Assistant's origin the helper waits on when `preload` is false.
pub const IDLE_PATH: &str = "/robots.txt";

impl Default for WebCfg {
    fn default() -> Self {
        WebCfg {
            enabled: false,
            path: "/lovelace/0".into(),
            scale: 1.25,
            socket: "/run/home-companion-web/home-companion-web.sock".into(),
            governor: "performance".into(),
            freeze_after_seconds: 360.0,
            idle_return_seconds: 0.0,
            edge_swipe: true,
            home_button_seconds: 4.0,
            heavy_views: Vec::new(),
            preload: true,
        }
    }
}

impl WebCfg {
    pub fn validate(&self) -> Result<(), String> {
        if !(0.5..=4.0).contains(&self.scale) {
            return Err(format!("web.scale {}: between 0.5 and 4", self.scale));
        }
        if self.freeze_after_seconds < 0.0 || self.idle_return_seconds < 0.0 {
            return Err("web: times must not be negative".into());
        }
        if !(0.0..=600.0).contains(&self.home_button_seconds) {
            return Err(format!(
                "web.home_button_seconds {}: between 0 (always shown) and 600",
                self.home_button_seconds
            ));
        }
        if self.enabled && self.socket.is_empty() {
            return Err("web.socket is empty".into());
        }
        if !self.path.starts_with('/') {
            return Err(format!("web.path {:?}: a path, starting with /", self.path));
        }
        for p in &self.heavy_views {
            if !p.starts_with('/') {
                return Err(format!("web.heavy_views {p:?}: a path, starting with /"));
            }
        }
        Ok(())
    }
}

/// "http://host:8123/lovelace/0" → "http://host:8123".
pub fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty()).then(|| format!("{scheme}://{host}"))
}

/// The page the helper opens: `path` on Home Assistant's origin, e.g.
/// ("http://ha.example:8123/", "/lovelace/0") → "http://ha.example:8123/lovelace/0".
pub fn page_url(ha_url: &str, path: &str) -> Option<String> {
    Some(format!("{}{path}", origin(ha_url)?))
}

/// The `hassTokens` JSON the helper writes into the page's localStorage (`--token-stdin`), for
/// a long-lived token: no refresh token, an expiry far away.
pub fn hass_tokens(url: &str, token: &str) -> Result<String, String> {
    let origin = origin(url).ok_or("home_assistant.url is not set")?;
    let token = token.trim();
    if token.is_empty() {
        return Err("the token file is empty".into());
    }
    Ok(serde_json::json!({
        "hassUrl": origin,
        "clientId": format!("{origin}/"),
        "access_token": token,
        "token_type": "Bearer",
        "expires_in": 1800,
        "refresh_token": "",
        "expires": 4_102_444_800_000u64,
    })
    .to_string())
}

/// The path of Home Assistant's frontend that shows `view` (BrainMsg::ShowView): a dashboard
/// path as it is; a camera as the more-info dialog over the dashboard (`dashboard`, the view's
/// usual page), which the frontend opens from its `more-info-entity-id` query parameter (since
/// 2025: src/common/url/more-info-query-params.ts, restored on every `location-changed`). None:
/// not a path of the same origin, or not a camera's entity id.
pub fn view_path(view: &crate::brain_link::View, dashboard: &str) -> Option<String> {
    use crate::brain_link::View;
    let same_origin =
        |p: &str| p.starts_with('/') && !p.starts_with("//") && !p.chars().any(|c| c.is_control());
    match view {
        View::Path(p) => same_origin(p).then(|| p.clone()),
        View::Camera(e) => {
            let ok = e.strip_prefix("camera.").is_some_and(|o| {
                !o.is_empty()
                    && o.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            });
            if !ok || !same_origin(dashboard) {
                return None;
            }
            let base = dashboard.split('#').next().unwrap_or(dashboard);
            let sep = if base.contains('?') { '&' } else { '?' };
            Some(format!("{base}{sep}more-info-entity-id={e}"))
        }
    }
}

/// A `javascript:` URL that moves the loaded frontend to `path` the way its own links do
/// (src/common/navigate.ts: `history.pushState` and a `location-changed` event): no reload,
/// the dashboard is there at once.
pub fn navigate_url(path: &str) -> String {
    let p = serde_json::to_string(path).unwrap_or_else(|_| "\"/\"".into());
    javascript_url(&format!(
        "history.pushState(null,'',{p});\nwindow.dispatchEvent(new CustomEvent('location-changed',{{detail:{{replace:false}}}}));\n"
    ))
}

/// `home-companion web-login`: the hassTokens JSON line for `home-companion-web --token-stdin`. Linked by QR code
/// (`<state_dir>/ha-auth.json`): the access token, refreshed when it is about to expire, with
/// the refresh token and the link's client id, so Home Assistant's frontend refreshes it by
/// itself; else the long-lived token of `[home_assistant] token_file`. Printed to standard
/// output only (a pipe to the helper), never logged.
pub fn login_line(cfg: &crate::config::Config) -> Result<String, String> {
    let ha = &cfg.home_assistant;
    match cfg.ha_auth().linked_tokens() {
        Ok(Some(t)) => return linked_hass_tokens(&ha.url, &t),
        Ok(None) => {}
        Err(e) => return Err(format!("Home Assistant link: {e}")),
    }
    let token = std::fs::read_to_string(Path::new(&ha.token_file))
        .map_err(|e| format!("{}: {e}", ha.token_file))?;
    hass_tokens(&ha.url, &token)
}

/// hassTokens of linked tokens (Home Assistant's frontend: `expires` in milliseconds).
pub fn linked_hass_tokens(url: &str, t: &crate::ha::auth::Tokens) -> Result<String, String> {
    let origin = origin(url).ok_or("home_assistant.url is not set")?;
    let now = crate::ha::auth::now_secs();
    Ok(serde_json::json!({
        "hassUrl": origin,
        "clientId": t.client_id,
        "access_token": t.access_token,
        "token_type": "Bearer",
        "expires_in": t.expires_at.saturating_sub(now),
        "refresh_token": t.refresh_token,
        "expires": t.expires_at * 1000,
    })
    .to_string())
}

/// `home-companion web-url`: the page for `home-companion-web --url`, from `[home_assistant] url` and `[web] path`.
/// Fails while `[web] enabled` is false: home-companion-web.service uses it as its `ExecCondition`, so the
/// helper (and its few hundred MB) does not run when "Casa" is off.
pub fn url_line(ha: &crate::config::HomeAssistantCfg, web: &WebCfg) -> Result<String, String> {
    if !web.enabled {
        return Err("web.enabled is false".into());
    }
    let path = if web.preload {
        web.path.as_str()
    } else {
        IDLE_PATH
    };
    page_url(&ha.url, path).ok_or_else(|| "home_assistant.url is not an http(s) URL".into())
}

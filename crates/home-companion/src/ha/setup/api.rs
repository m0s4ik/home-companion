// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Home Assistant's APIs on the device.

use super::*;

pub struct HaApi {
    url: String,
    token: String,
    ws: WebSocket<std::net::TcpStream>,
    next_id: u64,
    timeout: Duration,
}

impl HaApi {
    pub fn connect(url: &str, token: &str) -> Result<HaApi, String> {
        let Endpoint { host, port, path } = endpoint(url)?;
        let timeout = Duration::from_secs(30);
        let mut ws = WebSocket::connect(&host, port, &path, Duration::from_secs(10))
            .map_err(|e| format!("{host}:{port}: {e}"))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let msg = match ws.read().map_err(|e| e.to_string())? {
                Some(Message::Text(t)) => t,
                Some(Message::Close) => return Err("closed during authentication".into()),
                None if Instant::now() < deadline => continue,
                None => return Err("no answer to the authentication".into()),
            };
            let v: Value = serde_json::from_str(&msg).unwrap_or(Value::Null);
            match s(&v, "type") {
                "auth_required" => ws
                    .send_text(&json!({"type": "auth", "access_token": token}).to_string())
                    .map_err(|e| e.to_string())?,
                "auth_ok" => break,
                "auth_invalid" => return Err(format!("token refused: {}", s(&v, "message"))),
                _ => {}
            }
        }
        Ok(HaApi {
            url: url.to_string(),
            token: token.to_string(),
            ws,
            next_id: 1,
            timeout,
        })
    }
}

impl Drop for HaApi {
    fn drop(&mut self) {
        self.ws.close();
    }
}

impl Api for HaApi {
    fn ws(&mut self, mut msg: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        msg["id"] = json!(id);
        let what = s(&msg, "type").to_string();
        self.ws
            .send_text(&msg.to_string())
            .map_err(|e| e.to_string())?;
        let deadline = Instant::now() + self.timeout;
        loop {
            let t = match self.ws.read().map_err(|e| e.to_string())? {
                Some(Message::Text(t)) => t,
                Some(Message::Close) => return Err("Home Assistant closed the connection".into()),
                None if Instant::now() < deadline => continue,
                None => return Err(format!("{what}: no answer")),
            };
            let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
            if v.get("id").and_then(Value::as_u64) != Some(id) || s(&v, "type") != "result" {
                continue;
            }
            if v.get("success") == Some(&json!(true)) {
                return Ok(v.get("result").cloned().unwrap_or(Value::Null));
            }
            let e = v.get("error").cloned().unwrap_or(Value::Null);
            return Err(format!("{what}: {} {}", s(&e, "code"), s(&e, "message")));
        }
    }

    fn rest(
        &mut self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        let bytes = body.map(|b| b.to_string().into_bytes());
        let r = auth::http(
            &self.url,
            method,
            path,
            Some(&self.token),
            bytes.as_deref().map(|b| ("application/json", b)),
            4 << 20,
            self.timeout,
        )
        .map_err(|e| format!("{method} {path}: {e}"))?;
        let v = serde_json::from_str(&r.body).unwrap_or(Value::Null);
        if r.status >= 400 {
            let why = v
                .get("message")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or(r.body.chars().take(200).collect());
            return Err(format!("{method} {path}: HTTP {} {why}", r.status));
        }
        Ok((r.status, v))
    }
}

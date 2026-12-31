// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

/// What the fake Home Assistant does with a request.
#[derive(Clone)]
pub(crate) enum Answer {
    /// Status, content type, body.
    Http(u16, &'static str, Vec<u8>),
    /// A redirect there.
    Elsewhere(String),
    /// The head, then a byte now and then, for ever.
    Drips,
}

/// Home Assistant's cameras: every request is kept and answered with the answer of the moment.
#[derive(Clone)]
pub(crate) struct FakeCameras {
    pub url: String,
    pub answer: Arc<Mutex<Answer>>,
    pub requests: Arc<Mutex<Vec<String>>>,
}

impl FakeCameras {
    pub(crate) fn start(answer: Answer) -> FakeCameras {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let fake = FakeCameras {
            url: format!("http://{}", l.local_addr().unwrap()),
            answer: Arc::new(Mutex::new(answer)),
            requests: Arc::default(),
        };
        let f = fake.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let f = f.clone();
                std::thread::spawn(move || f.serve(s));
            }
        });
        fake
    }

    fn serve(&self, mut s: std::net::TcpStream) {
        let mut req = Vec::new();
        let mut buf = [0u8; 2048];
        while !req.ends_with(b"\r\n\r\n") {
            match s.read(&mut buf) {
                Ok(n) if n > 0 => req.extend_from_slice(&buf[..n]),
                _ => return,
            }
        }
        self.requests
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(&req).into_owned());
        let answer = self.answer.lock().unwrap().clone();
        let _ = match answer {
            Answer::Http(status, kind, body) => write!(
                s,
                "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
                body.len()
            )
            .and_then(|()| s.write_all(&body)),
            Answer::Elsewhere(to) => write!(
                s,
                "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n"
            ),
            Answer::Drips => {
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\n\r\n");
                while s.write_all(b"\xff").is_ok() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Ok(())
            }
        };
    }

    pub(crate) fn asked(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    /// The device linked to it, its token in `dir`.
    pub(crate) fn cameras(&self, dir: &Path) -> Cameras {
        let token = dir.join("ha-token");
        std::fs::write(&token, "T0KEN\n").unwrap();
        Cameras {
            url: self.url.clone(),
            auth: Arc::new(Auth::new(&self.url, &token, dir)),
        }
    }
}

pub(crate) fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let rgb: Vec<u8> = (0..w * h)
        .flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90])
        .collect();
    crate::ui::capture::encode_jpeg(&rgb, w, h).unwrap()
}

pub(crate) fn picture(w: u32, h: u32) -> Answer {
    Answer::Http(200, "image/jpeg", jpeg(w, h))
}

fn tmpdir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "home-companion-still-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn size(still: &[u8]) -> Result<(u32, u32), String> {
    decode(still, &mut Vec::new())
}

fn away(r: Result<Vec<u8>, NoStill>) -> String {
    match r {
        Err(NoStill::Away(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_still_is_asked_with_the_token_and_both_sides() {
    let dir = tmpdir("ask");
    let ha = FakeCameras::start(picture(320, 180));
    let cameras = ha.cameras(&dir);
    let got = cameras
        .still("camera.front_door", (292, 164), &|| false)
        .unwrap();
    assert_eq!(size(&got).unwrap(), (320, 180));
    let req = ha.requests.lock().unwrap()[0].clone();
    assert!(
        req.starts_with(
            "GET /api/camera_proxy/camera.front_door?width=292&height=164 HTTP/1.1\r\n"
        ),
        "{req}"
    );
    assert!(req.contains("Authorization: Bearer T0KEN\r\n"), "{req}");

    // Not a camera's id: nothing is asked.
    for bad in ["camera.a/../../states", "light.kitchen", "camera.a?x=1"] {
        away(cameras.still(bad, (292, 164), &|| false));
    }
    assert_eq!(ha.asked(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_home_assistant_may_answer_instead() {
    let dir = tmpdir("answers");
    let ha = FakeCameras::start(Answer::Http(401, "text/plain", b"401: Unauthorized".into()));
    let cameras = ha.cameras(&dir);
    let ask = || cameras.still("camera.front_door", (292, 164), &|| false);
    assert_eq!(ask(), Err(NoStill::Refused));
    *ha.answer.lock().unwrap() = Answer::Http(404, "text/plain", b"404: Not Found".into());
    assert_eq!(away(ask()), "HTTP 404");
    // The token never follows a redirect.
    let other = FakeCameras::start(picture(320, 180));
    *ha.answer.lock().unwrap() = Answer::Elsewhere(format!("{}/x.jpg", other.url));
    assert_eq!(away(ask()), "HTTP 302");
    assert_eq!(other.asked(), 0);
    // More bytes than a picture has.
    *ha.answer.lock().unwrap() = Answer::Http(200, "image/jpeg", vec![0; MAX_BYTES + 1]);
    assert!(away(ask()).contains("too large"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A server that never ends does not hold the thread: not past the limit, nor after the card closed.
#[test]
fn a_slow_answer_is_given_up() {
    let dir = tmpdir("slow");
    let ha = FakeCameras::start(Answer::Drips);
    let t = Instant::now();
    let r = auth::http_within(
        &ha.url,
        "/x",
        "T",
        MAX_BYTES,
        Duration::from_millis(300),
        &|| false,
    );
    assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    let closed = || t.elapsed() > Duration::from_millis(600);
    away(ha.cameras(&dir).still("camera.a", (292, 164), &closed));
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_a_picture_of_a_size_we_can_hold_is_decoded() {
    assert_eq!(size(&jpeg(1920, 1080)).unwrap(), (1920, 1080));
    let e = size(&jpeg(2560, 1440)).unwrap_err();
    assert!(e.contains("2560x1440"), "{e}");
    // The header alone says it: 65500 x 65500 would be 17 GB.
    let mut huge = jpeg(16, 16);
    let sides = huge.windows(2).position(|w| w == [0xff, 0xc0]).unwrap() + 5;
    huge[sides..sides + 4].copy_from_slice(&[0xff, 0xdc, 0xff, 0xdc]);
    assert!(size(&huge).unwrap_err().contains("65500x65500"));
    for not in [
        &b"<html>login</html>"[..],
        b"GIF89a\x01\x00\x01\x00\x00\x00\x00;",
        b"",
        &jpeg(320, 180)[..40],
    ] {
        assert!(size(not).is_err(), "{not:?}");
    }
}

/// One after the other in the same memory, whatever the colours: the pixels are `image`'s own.
#[test]
fn stills_are_decoded_in_the_same_memory() {
    use image::DynamicImage;
    let png = |i: DynamicImage| {
        let mut out = Cursor::new(Vec::new());
        i.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let colours = image::load_from_memory(&jpeg(320, 180)).unwrap();
    let mut rgba = Vec::new();
    let mut place = None;
    for still in [
        jpeg(320, 180),
        jpeg(320, 180),
        jpeg(160, 90),
        png(colours.to_luma8().into()),
        png(colours.to_rgb8().into()),
        png(colours.to_rgba8().into()),
    ] {
        let (w, h) = decode(&still, &mut rgba).unwrap();
        let whole = image::load_from_memory(&still).unwrap().into_rgba8();
        assert_eq!((w, h), whole.dimensions());
        assert!(rgba == whole.into_raw(), "{w}x{h}");
        assert_eq!(*place.get_or_insert(rgba.as_ptr()), rgba.as_ptr());
    }
    // Others are made RGBA too.
    let deep = png(colours.to_luma_alpha16().into());
    decode(&deep, &mut rgba).unwrap();
    assert_eq!(rgba.len(), 320 * 180 * 4);
}

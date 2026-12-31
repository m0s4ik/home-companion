// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

#[test]
fn the_moments_poses_fall_back_to_idle() {
    for s in [State::Link, State::Working, State::Satisfied, State::Nod] {
        assert_eq!(s.fallback(), Some(State::Idle), "{s}");
        assert_eq!(State::from_name(s.name()), Some(s));
    }
    assert!(ANIMATIONS.contains(&"offline") && ANIMATIONS.contains(&"cord"));
    for name in [
        "ha_in",
        "ha_hold",
        "ha_type_in",
        "ha_type",
        "ha_type_out",
        "ha_out",
        "link_in",
        "link_hold",
        "link_out",
        "satisfied_in",
        "satisfied_hold",
        "satisfied_out",
        "nod",
    ] {
        assert!(ANIMATIONS.contains(&name), "{name}");
    }
}

/// Every character in the repository follows the format, poses aligned
/// included (the check for pull requests).
#[test]
fn repo_characters_are_valid() {
    let mut found = 0;
    for entry in std::fs::read_dir(repo_characters()).unwrap() {
        let path = entry.unwrap().path();
        if !path.is_dir() {
            continue;
        }
        found += 1;
        let errors = match load(&path) {
            Ok(c) => check_alignment(&c)
                .into_iter()
                .chain(check_animations(&c))
                .collect(),
            Err(errors) => errors,
        };
        if !errors.is_empty() {
            panic!("{}:\n  {}", path.display(), errors.join("\n  "));
        }
    }
    assert!(found > 0, "no characters found");
}

#[test]
fn japanese_signs_only_in_japanese() {
    for c in ['日', 'あ', 'ア', '。', '（', '−'] {
        assert!(printable_in("ja", c) && !printable_in("en", c), "{c}");
    }
    assert!(printable_in("ja", 'A') && !printable_in("ja", '\n'));
}

#[test]
fn alfred() {
    let c = load(&repo_characters().join("alfred")).unwrap();
    assert_eq!(c.pose_size, (1024, 1024));
    assert_eq!(c.languages().collect::<Vec<_>>(), ["en", "it", "nl", "de", "ja"]);
    assert_eq!(c.phrases("it").listening, "La ascolto…");
    assert_eq!(c.phrases("nl").listening, "Ik luister…");
    assert_eq!(c.phrases("de").listening, "Ich höre zu…");
    assert_eq!(c.phrases("xx").listening, "I'm listening…"); // unknown language: the first one
    assert_eq!(c.voices[..2], ["cedar", "onyx"]);
    assert_eq!(preferred_voices(&c.dir), c.voices);
    assert!(preferred_voices(Path::new("/nonexistent")).is_empty());
    assert_eq!(
        c.pose(State::Offline).1,
        Crop {
            x0: 128,
            y0: 0,
            x1: 888,
            y1: 1024
        }
    );
    assert!(
        c.pose(State::TimerFinished)
            .0
            .ends_with("poses/speaking.png")
    ); // fallback
    assert!(c.pose(State::Sleeping).0.ends_with("poses/sleeping.png"));
    assert!(c.has_pose(State::Sleeping));
    assert_eq!(c.color(State::Offline), c.color(State::Idle));
    // Animations: the loading sheet holds idle and wake-up; the ringing timer moves like speaking.
    assert_eq!(
        c.animation("idle").unwrap().file,
        c.animation("loading").unwrap().file
    );
    assert_eq!(c.animation("wake").unwrap().frames(), 80);
    // The night: one sheet, fall asleep, sleep (now and then), wake up.
    let night = ["fall_asleep", "sleeping", "wake_from_sleep"].map(|n| c.animation(n).unwrap());
    assert!(night.iter().all(|a| a.file == night[0].file));
    assert_eq!(night[1].pause, 60.0);
    assert_eq!(night.map(|a| a.frames()), [80, 64, 80]);
    // The settings pages: one sheet, the toolbox out, the spanner looked at now and then, put away.
    let tools = ["settings_in", "settings_hold", "settings_out"].map(|n| c.animation(n).unwrap());
    assert!(tools.iter().all(|a| a.file == tools[0].file));
    assert_eq!(
        tools.map(|a| (a.first, a.end)),
        [(0, 32), (32, 144), (144, 176)]
    );
    assert_eq!(tools[1].pause, 12.0);
    // The microphone's lamp, left of the head, and the pull at its cord.
    let lamp = c.lamp.as_ref().unwrap();
    assert!(lamp.file.ends_with("poses/lamp.png"));
    assert!(lamp.rect[0] >= c.crop.x0 as f32 && lamp.rect[2] <= c.mouth.x0 as f32);
    assert_eq!((c.animation("cord").unwrap().frames(), lamp.pull), (64, 32));
    // Its cord follows the fist from the grip to the opening, the farthest at the pull.
    let cord = lamp.cord.as_ref().unwrap();
    assert_eq!((cord.first, cord.pull.len()), (24, 16));
    let down = |i: u32| cord.pull[(i - cord.first) as usize][1];
    assert!(down(24) == 0.0 && down(39) == 0.0);
    assert!((24..40).all(|i| down(i) <= down(lamp.pull)));
    // The laptop: one sheet; he rests between two rounds of the holding and of the typing.
    let ha = [
        "ha_in",
        "ha_hold",
        "ha_type_in",
        "ha_type",
        "ha_type_out",
        "ha_out",
    ]
    .map(|n| c.animation(n).unwrap());
    assert!(ha.iter().all(|a| a.file == ha[0].file));
    assert_eq!(ha.map(|a| a.pause), [0.0, 12.0, 0.0, 8.0, 0.0, 0.0]);
    assert_eq!(
        ha.map(|a| (a.first, a.end)),
        [
            (0, 35),
            (35, 99),
            (99, 118),
            (118, 166),
            (166, 185),
            (185, 220)
        ]
    );
    // The moments: link and satisfied in, a loop, out; the nod once.
    let link = ["link_in", "link_hold", "link_out"].map(|n| c.animation(n).unwrap());
    assert_eq!(
        link.map(|a| (a.first, a.end)),
        [(0, 39), (39, 103), (103, 144)]
    );
    let sat = ["satisfied_in", "satisfied_hold", "satisfied_out"].map(|n| c.animation(n).unwrap());
    assert_eq!(sat.map(|a| (a.first, a.end)), [(0, 20), (20, 52), (52, 71)]);
    assert_eq!(c.animation("nod").unwrap().frames(), 25);
    assert_eq!(
        c.state_animation(State::TimerFinished).unwrap().name,
        "speaking"
    );
    assert!(c.state_animation(State::Idle).is_none());
    assert_eq!(c.state_animation(State::Offline).unwrap().name, "offline");
}

/// The sheet format: frame 0 complete, then only the changed pixels.
#[test]
fn sheet_decodes_deltas() {
    let dir = std::env::temp_dir().join(format!("character-sheet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s.png");
    // 3x2 frames, 3 frames: frame 1 changes pixel (1,0), frame 2 changes nothing.
    let mut data = vec![0u8; 3 * 6 * 4];
    for p in 0..6 {
        data[p * 4..p * 4 + 4].copy_from_slice(&[10, 20, 30, 255]);
    }
    data[(6 + 1) * 4..(6 + 1) * 4 + 4].copy_from_slice(&[200, 100, 50, 255]);
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(&path).unwrap()),
        3,
        6,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.write_header().unwrap().write_image_data(&data).unwrap();
    let s = Sheet::load(&path, (3, 2)).unwrap();
    assert_eq!(s.frames.len(), 3);
    assert_eq!(
        s.frames[0].runs,
        vec![Run { start: 0, len: 3 }, Run { start: 3, len: 3 }]
    );
    assert_eq!(s.frames[1].runs, vec![Run { start: 1, len: 1 }]);
    assert_eq!(s.frames[1].rows, Some((0, 0)));
    assert_eq!(s.frames[2].rows, None);
    assert_eq!(&s.frame(2)[4..8], &[200, 100, 50, 255]);
    assert_eq!(&s.frame(0)[4..8], &[10, 20, 30, 255]);
    // A transparent pixel in frame 0 is refused.
    data[0..4].copy_from_slice(&[0, 0, 0, 0]);
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(&path).unwrap()),
        3,
        6,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.write_header().unwrap().write_image_data(&data).unwrap();
    assert!(
        Sheet::load(&path, (3, 2))
            .unwrap_err()
            .contains("frame 0 must be opaque")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// A pose moved down by 40 px is reported (the check that caught Alfred's listening pose).
#[test]
fn misaligned_pose_is_reported() {
    let alfred = repo_characters().join("alfred");
    let dir = std::env::temp_dir()
        .join(format!("character-align-{}", std::process::id()))
        .join("alfred");
    std::fs::create_dir_all(dir.join("poses")).unwrap();
    std::fs::copy(alfred.join("character.toml"), dir.join("character.toml")).unwrap();
    std::os::unix::fs::symlink(alfred.join("animations"), dir.join("animations")).unwrap();
    for e in std::fs::read_dir(alfred.join("poses")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dir.join("poses").join(e.file_name())).unwrap();
    }
    // listening.png = idle.png shifted down by 40 rows.
    let mut decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(alfred.join("poses/idle.png")).unwrap(),
    ));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    let line = info.line_size;
    let mut shifted = data[..line * info.height as usize].to_vec();
    shifted.copy_within(0..line * (info.height as usize - 40), line * 40);
    let out = std::fs::File::create(dir.join("poses/listening.png")).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(out), info.width, info.height);
    enc.set_color(info.color_type);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .unwrap()
        .write_image_data(&shifted)
        .unwrap();

    let errors = check_alignment(&load(&dir).unwrap()).join("\n");
    assert!(
        errors.contains("poses/listening.png: the feet end at y"),
        "{errors}"
    );
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// Without its lamp Alfred is a character all the same; the pull at its cord is not.
#[test]
fn the_lamp_is_optional() {
    let alfred = repo_characters().join("alfred");
    let dir = std::env::temp_dir()
        .join(format!("character-lamp-{}", std::process::id()))
        .join("alfred");
    std::fs::create_dir_all(&dir).unwrap();
    for d in ["poses", "animations"] {
        std::os::unix::fs::symlink(alfred.join(d), dir.join(d)).unwrap();
    }
    let toml = std::fs::read_to_string(alfred.join("character.toml")).unwrap();
    let cut = |t: &str, table: &str| {
        let from = t.find(table).unwrap();
        let len = t[from + 1..].find("\n[").map_or(t.len() - from, |n| n + 1);
        format!("{}{}", &t[..from], &t[from + len..])
    };
    let write = |t: &str| std::fs::write(dir.join("character.toml"), t).unwrap();
    let no_lamp = cut(&cut(&toml, "[lamp.cord]"), "[lamp]");
    write(&no_lamp);
    assert!(load(&dir).unwrap_err()[0].contains("there is no [lamp]"));
    write(&cut(&no_lamp, "[animations.cord]"));
    assert_eq!(load(&dir).unwrap().lamp, None);
    write(&toml.replace("pull = 32", "pull = 64"));
    assert!(load(&dir).unwrap_err()[0].contains("lamp.pull = 64"));
    // Nor need it have a glow or a cord that moves; what it has must fit.
    write(&cut(&toml, "[lamp.cord]").replace("glow = \"poses/lamp-glow.png\"\n", ""));
    let plain = load(&dir).unwrap().lamp.unwrap();
    assert_eq!((plain.glow, plain.cord), (None, None));
    for (from, to, want) in [
        ("first = 24", "first = 49", "last frame"),
        ("knob = 162.0", "knob = 10.0", "lamp.cord.knob"),
        ("swing = 4.3", "swing = 900", "farther"),
        ("65.2", "650", "farther"),
        ("poses/lamp-glow", "poses/idle", "not the size"),
        ("poses/lamp-cord", "lamp-cord", "must be in poses/"),
    ] {
        write(&toml.replace(from, to));
        let e = load(&dir).unwrap_err().join("\n");
        assert!(e.contains(want), "{to}: {e}");
    }
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// The cut-out of a sheet is optional; one that is there must fit it.
#[test]
fn a_cut_out_fits_its_sheet() {
    let alfred = repo_characters().join("alfred");
    let dir = std::env::temp_dir()
        .join(format!("character-cut-{}", std::process::id()))
        .join("alfred");
    std::fs::create_dir_all(&dir).unwrap();
    for d in ["poses", "animations"] {
        std::os::unix::fs::symlink(alfred.join(d), dir.join(d)).unwrap();
    }
    let toml = std::fs::read_to_string(alfred.join("character.toml")).unwrap();
    let load_with = |cut: &str| {
        let t = toml.replace("cut = \"night-cut.png\"\n", cut);
        std::fs::write(dir.join("character.toml"), t).unwrap();
        load(&dir)
    };
    let of = |c: Character| c.animation("sleeping").unwrap().cut.clone();
    assert_eq!(of(load_with("").unwrap()), None);
    let cut = "cut = \"night-cut.png\"\n";
    assert!(of(load_with(cut).unwrap()).is_some_and(|c| c.is_file()));
    for (name, want) in [
        ("none.png", "none.png"),
        ("night.png", "must be 8-bit grey"),
        ("../poses/idle.png", "must be next to its sheet"),
    ] {
        let e = load_with(&format!("cut = \"{name}\"\n")).unwrap_err();
        assert!(e.join("\n").contains(want), "{name}: {e:?}");
    }
    // Another sheet's.
    let other = toml.replacen(
        "file = \"animations/loading.png\"",
        &format!("file = \"animations/loading.png\"\n{cut}"),
        1,
    );
    std::fs::write(dir.join("character.toml"), other).unwrap();
    assert!(load(&dir).unwrap_err()[0].contains("not the size of"));
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn problems_are_listed() {
    let dir = std::env::temp_dir()
        .join(format!("character-test-{}", std::process::id()))
        .join("bad");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("character.toml"),
        r##"format = 2
id = "Bad"
name = "Bad"
license = "proprietary"
languages = ["it"]
wake_word = "Hey “Bad”"
crop = [0, 0, 10, 10]
mouth = [2, 2, 4, 4]
[colors]
background = "#000000"
idle = "red"
[animations.dance]
file = "animations/dance.png"
size = [1, 1]
frames = [0, 1]
fps = 16
rect = [0, 0, 1, 1]
[animations.idle]
file = "../idle.png"
size = [1, 1]
frames = [2, 1]
fps = 0
rect = [0, 0, 1, 1]
[lamp]
file = "lamp.png"
rect = [5, 5, 5, 9]
"##,
    )
    .unwrap();
    let errors = load(&dir).unwrap_err().join("\n");
    for want in [
        "format 2",
        "directory name",
        "lowercase",
        "license",
        "U+201C",
        "has no [phrases.it]",
        "not \"#rrggbb\"",
        "poses/idle.png is missing",
        "colors.listening is missing",
        "animations.dance: not one of",
        "animations.idle.fps",
        "animations.idle.frames",
        "must be in animations/",
        "must be in poses/",
        "lamp.rect",
    ] {
        assert!(errors.contains(want), "missing {want:?} in:\n{errors}");
    }
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

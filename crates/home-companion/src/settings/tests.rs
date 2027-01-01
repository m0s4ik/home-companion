// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

#[test]
fn the_room_goes_into_the_name_and_the_area() {
    let dir = std::env::temp_dir().join(format!("hc-room-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let s = Settings::in_dir(&dir);
    assert_eq!(s.room(), None);
    let mut room = Room {
        id: "kitchen".into(),
        name: "Kitchen".into(),
        called: "Kitchen".into(),
    };
    s.save_room(&room).unwrap();
    assert_eq!(s.room(), Some(room.clone()));
    let mut cfg = crate::config::Config::default();
    cfg.satellite.name = "Alfred".into();
    apply(&mut cfg, &s);
    assert_eq!(
        (cfg.satellite.name.as_str(), cfg.satellite.area.as_str()),
        ("Alfred Kitchen", "Kitchen")
    );
    // Moved after the setup: the area follows, the name stays.
    room.id = "study".into();
    room.name = "Study".into();
    s.save_room(&room).unwrap();
    let mut cfg = crate::config::Config::default();
    cfg.satellite.name = "Alfred".into();
    apply(&mut cfg, &s);
    assert_eq!(
        (cfg.satellite.name.as_str(), cfg.satellite.area.as_str()),
        ("Alfred Kitchen", "Study")
    );
    assert_eq!(
        named_with_room("Alfred kitchen", "Kitchen"),
        "Alfred kitchen"
    );
    assert_eq!(named_with_room("Alfred", ""), "Alfred");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wake_sensitivity_steps_around_the_base() {
    use WakeSensitivity::*;
    let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
    assert!(near(Normal.cutoff(0.96), 0.96));
    assert!(near(More.cutoff(0.96), 0.92));
    assert!(near(Less.cutoff(0.96), 0.98));
    assert!(near(Less.cutoff(0.98), 0.99), "never past 0.99");
    assert!(near(Less.cutoff(0.995), 0.995), "a base above 0.99 stays");
    assert!(near(More.cutoff(0.02), 0.0));
    for s in [Less, Normal, More] {
        assert_eq!(WakeSensitivity::from_key(s.key()), Some(s));
        assert_eq!(WakeSensitivity::from_step(s.step()), s);
    }
    assert_eq!(WakeSensitivity::from_step(-5), Less);
    assert_eq!(WakeSensitivity::from_step(7), More);
    assert_eq!(WakeSensitivity::from_key("loud"), None);
}

#[test]
fn listen_sound_keys_and_steps() {
    for s in ListenSound::ALL {
        assert_eq!(ListenSound::from_key(s.key()), Some(s));
        assert_eq!(ListenSound::from_step(s.step()), s);
    }
    assert_eq!(ListenSound::from_step(-1), ListenSound::Always);
    assert_eq!(ListenSound::from_step(3), ListenSound::Never);
    assert_eq!(ListenSound::from_key("loud"), None);
}

/// The screen, the core and the radio write at once: every change stays (m8 of the
/// review).
#[test]
fn concurrent_writers_keep_every_change() {
    let dir = std::env::temp_dir().join(format!("hc-settings-race-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    let st = |n: u32| crate::radio::Station {
        name: format!("Example {n}"),
        url: format!("https://radio.example/{n}"),
        ..Default::default()
    };
    std::thread::scope(|sc| {
        let a = &s;
        sc.spawn(move || {
            for n in 0..60 {
                a.save_radio_favourites(&[st(n)]);
            }
        });
        sc.spawn(move || {
            for n in 0..60 {
                a.save_radio_last(&st(100 + n));
            }
        });
        sc.spawn(move || {
            for n in 0..60u32 {
                a.save_logged("volume", (n as i64).into());
            }
        });
    });
    assert_eq!(s.radio_favourites(), [st(59)]);
    assert_eq!(s.radio_last(), Some(st(159)));
    assert_eq!(s.table().unwrap()["volume"].as_integer(), Some(59));
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".new"))
        .collect();
    assert!(left.is_empty(), "no temporary file left");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn radio_favourites_read_tolerantly() {
    use crate::radio::Station;
    let dir = std::env::temp_dir().join(format!("home-companion-radio-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = Settings::in_dir(&dir);
    assert!(s.radio_favourites().is_empty() && s.radio_last().is_none());
    // An older or hand-edited file: unknown keys, a broken entry, a repeat, a bad address.
    std::fs::write(
        &s.path,
        r#"volume = 40
[radio]
future = "kept"
[[radio.stations]]
uuid = "0a1b2c3d-0000-4000-8000-000000000001"
name = "Example One"
url = "https://radio.example/one"
codec = "MP3"
bitrate = 128
tags = ["jazz"]
country = "IT"
colour = "blue"
[[radio.stations]]
name = "No address"
[[radio.stations]]
name = "Bad"
url = "file:///etc/passwd"
[[radio.stations]]
uuid = "0A1B2C3D-0000-4000-8000-000000000001"
name = "Repeat"
url = "https://radio.example/again"
[[radio.stations]]
name = "By hand"
url = "http://radio.example:8000/live"
bitrate = "fast"
"#,
    )
    .unwrap();
    let l = s.radio_favourites();
    let names: Vec<&str> = l.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(
        names,
        ["Example One"],
        "a wrongly typed field drops its entry"
    );
    let mut l2 = l.clone();
    l2.push(Station::from_url("http://radio.example:8000/live").unwrap());
    s.save_radio_favourites(&l2);
    assert_eq!(s.radio_favourites(), l2);
    s.save_radio_last(&l2[1]);
    assert_eq!(s.radio_last().as_ref(), Some(&l2[1]));
    let text = std::fs::read_to_string(&s.path).unwrap();
    assert!(text.contains("future = \"kept\""), "{text}");
    assert!(text.contains("volume = 40"));
    let many: Vec<Station> = (0..30)
        .map(|n| Station::from_url(&format!("http://radio.example/{n}")).unwrap())
        .collect();
    s.save_radio_favourites(&many);
    assert_eq!(s.radio_favourites().len(), crate::radio::MAX_FAVOURITES);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quotes_read_tolerantly() {
    use crate::feeds::{QuoteChoice, Source};
    let dir = std::env::temp_dir().join(format!("home-companion-quotes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    assert!(s.quotes().is_empty());
    let q = |src, id: &str| QuoteChoice {
        source: src,
        id: id.into(),
        name: format!(" {id}\n"),
    };
    s.save_quotes(
        1,
        &[q(Source::Yahoo, "AAPL"), q(Source::Coingecko, "bitcoin")],
    );
    s.save_widgets(&[crate::ui::widgets::Kind::Quotes.into()], 20);
    let back = s.quotes().get(1).to_vec();
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].name, "AAPL");
    assert_eq!(back[1].key(), "coingecko:bitcoin");
    std::fs::write(
            &s.path,
            "[widgets]\nquotes = [{source = \"yahoo\", id = \"AAPL\", name = \"A\"}, \
             {source = \"yahoo\", id = \"AAPL\", name = \"again\"}, {source = \"ftp\", id = \"x\", name = \"\"}, \
             {source = \"yahoo\", id = \"../etc\", name = \"\"}, 7]\n",
        )
        .unwrap();
    assert_eq!(s.quotes().get(1).len(), 1);
    let many: Vec<QuoteChoice> = (0..12)
        .map(|i| q(Source::Yahoo, &format!("S{i}")))
        .collect();
    s.save_quotes(1, &many);
    assert_eq!(s.quotes().get(1).len(), crate::feeds::MAX_QUOTES);
    assert_eq!(s.widget_currency(), "usd");
    s.save_widget_currency("chf");
    assert_eq!(s.widget_currency(), "chf");
    s.save_widget_currency("btc");
    assert_eq!(s.widget_currency(), "usd");
    // The cities, the same way.
    let city = |id: u64, lat: f64| crate::feeds::CityChoice {
        id,
        name: "Berlin".into(),
        region: "Berlin".into(),
        country: "DE".into(),
        lat,
        lon: 13.41,
    };
    s.save_cities(
        1,
        &[city(1, 52.52), city(1, 52.52), city(2, 95.0), city(3, -1.0)],
    );
    let back = s.cities().get(1).to_vec();
    assert_eq!(back.iter().map(|c| c.id).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(
        s.quotes().get(1).len(),
        crate::feeds::MAX_QUOTES,
        "the markets are kept"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn widgets_default_on_and_read_back() {
    use crate::ui::widgets::{Kind, Page};
    let dir = std::env::temp_dir().join(format!("home-companion-widgets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    let defaults: Vec<Page> = Kind::ALL
        .into_iter()
        .filter(|k| *k != Kind::Home)
        .map(Page::from)
        .collect();
    assert_eq!(s.widgets(), (defaults.clone(), 20));
    assert_eq!(s.widget_order(), Page::all());
    // The order is the user's.
    s.save_widget_order(&[Kind::Shopping.into(), Kind::Next.into()]);
    assert_eq!(
        &s.widget_order()[..3],
        [Kind::Shopping, Kind::Next, Kind::Radio]
    );
    s.save_widgets(&[Kind::Next.into(), Kind::Shopping.into()], 0);
    assert_eq!(
        s.widgets(),
        (vec![Kind::Shopping.into(), Kind::Next.into()], 0)
    );
    s.save_widgets(&[], 60);
    assert_eq!(s.widgets(), (Vec::new(), 60));
    // Other keys are kept, and the order too.
    s.save_home_compact(true);
    assert_eq!(s.widgets(), (Vec::new(), 60));
    assert_eq!(s.widget_order()[0], Kind::Shopping);
    s.save_widgets_keys(|t| {
        t.insert("currency".into(), "eur".into());
    });
    s.save_widgets(&[Kind::Home.into()], 20);
    assert!(s.table().unwrap()["widgets"].get("currency").is_some());
    assert_eq!(s.widgets(), (vec![Kind::Home.into()], 20));
    // The first version's file: its pages in its order, the new ones on at the end
    // (who is home stays off); a page turned off there stays off.
    std::fs::write(
        &s.path,
        "[widgets]\non = [\"shopping\", \"stocks\", \"next\"]\nevery = 7\n",
    )
    .unwrap();
    let (on, every) = s.widgets();
    assert_eq!(every, 20);
    assert_eq!(
        on,
        [
            Kind::Shopping,
            Kind::Next,
            Kind::Radio,
            Kind::Sounds,
            Kind::Intercom,
            Kind::Notes,
            Kind::Check,
            Kind::Playing,
            Kind::Sensors,
            Kind::Quotes,
            Kind::Cities,
            Kind::Custom
        ]
    );
    // A first version's file with every page off: all stay off.
    std::fs::write(&s.path, "[widgets]\non = []\nevery = 30\n").unwrap();
    assert_eq!(s.widgets(), (Vec::new(), 30));
    std::fs::write(
        &s.path,
        "[widgets]\non = [\"shopping\", \"stocks\", \"next\"]\nevery = 7\n",
    )
    .unwrap();
    // Saved once: every page seen, turning one off sticks.
    s.save_widgets(&[Kind::Next.into()], 20);
    assert_eq!(s.widgets().0, [Kind::Next]);
    assert_eq!(s.widget_order()[0], Kind::Shopping);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file saved before a page existed (0.4.0 and the radio): the new page, on by default,
/// comes right after the last page that is on, not at the end of Settings → Widgets; saved
/// once, its place sticks.
#[test]
fn a_new_page_takes_its_place_among_the_pages_on() {
    use crate::ui::widgets::{Kind, Page};
    let dir = std::env::temp_dir().join(format!("home-companion-newpage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let before = "[widgets]\nevery = 20\non = [\"weather\", \"quotes\"]\n\
             order = [\"next\", \"weather\", \"quotes\", \"notes\", \"cities\", \"shopping\", \"sensors\", \"check\", \"playing\", \"home\", \"custom\"]\n\
             seen = [\"next\", \"quotes\", \"weather\", \"cities\", \"shopping\", \"notes\", \"sensors\", \"check\", \"playing\", \"home\", \"custom\"]\n";
    std::fs::write(&s.path, before).unwrap();
    let radio: Page = Kind::Radio.into();
    let sounds: Page = Kind::Sounds.into();
    let intercom: Page = Kind::Intercom.into();
    let order = s.widget_order();
    assert_eq!(
        order[..7],
        [
            Kind::Next.into(),
            Kind::Weather.into(),
            Kind::Quotes.into(),
            radio,
            sounds,
            intercom,
            Kind::Notes.into()
        ]
    );
    assert_eq!(order.len(), Kind::ALL.len());
    assert_eq!(
        s.widgets().0,
        [
            Kind::Weather.into(),
            Kind::Quotes.into(),
            radio,
            sounds,
            intercom
        ]
    );
    // Saved (a switch, the panel): order and seen written, the place sticks; turned off,
    // it stays where it is.
    let (on, every) = s.widgets();
    s.save_widgets(&on, every);
    assert_eq!(s.widget_order(), order);
    s.save_widgets(&on[..2], every);
    assert_eq!(s.widget_order(), order);
    assert_eq!(s.widgets().0, on[..2]);
    // Every page off, the radio, the sounds and the intercom not seen: the pages on, first.
    std::fs::write(
        &s.path,
        before.replace("on = [\"weather\", \"quotes\"]", "on = []"),
    )
    .unwrap();
    assert_eq!(s.widget_order()[..3], [radio, sounds, intercom]);
    assert_eq!(s.widgets().0, [radio, sounds, intercom]);
    // The first version's file with every page off stays untouched.
    std::fs::write(&s.path, "[widgets]\non = []\norder = [\"next\"]\n").unwrap();
    assert_eq!(s.widget_order(), Page::all());
    assert!(s.widgets().0.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The default order ([`Kind::ALL`]) is for who has none saved: a file written by a version
/// with another default (0.5.0: every page listed; 0.4.0: without the radio and the sounds)
/// keeps the order it had there, also once saved again.
#[test]
fn a_saved_order_outlives_a_new_default() {
    use crate::ui::widgets::Page;
    let dir = std::env::temp_dir().join(format!("home-companion-oldorder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let old =
        "next quotes weather cities shopping notes sensors check playing radio sounds home custom";
    let old_04 = "next quotes weather cities shopping notes sensors check playing home custom";
    let mine = "custom sounds quotes next home radio quotes-2 check weather notes playing shopping cities sensors";
    let list = |keys: &str| -> Vec<String> { keys.split(' ').map(String::from).collect() };
    let keys = |p: &[Page]| -> Vec<String> { p.iter().map(|p| p.key()).collect() };
    // Pages in the file, those on, the order that version showed, with the pages that came
    // later (the intercom) after the last one on: nothing else moves.
    for (order, on, shown) in [
        // 0.5.0: its default saved by a switch or the interval, all on; some off; the user's.
        (
            old,
            old.replace(" home", ""),
            "next quotes weather cities shopping notes sensors check playing radio sounds home custom intercom",
        ),
        (
            old,
            "weather radio".into(),
            "next quotes weather cities shopping notes sensors check playing radio intercom sounds home custom",
        ),
        (
            mine,
            "quotes next radio quotes-2".into(),
            "custom sounds quotes next home radio quotes-2 intercom check weather notes playing shopping cities sensors",
        ),
        // 0.4.0: the radio and the sounds after the last page on, as 0.5.0 places them.
        (
            old_04,
            "next quotes weather".into(),
            "next quotes weather radio sounds intercom cities shopping notes sensors check playing home custom",
        ),
    ] {
        let array = |keys: &str| format!("{:?}", list(keys));
        std::fs::write(
            &s.path,
            format!(
                "[widgets]\nevery = 20\non = {}\norder = {}\nseen = {}\n",
                array(&on),
                array(order),
                array(if order == old_04 { old_04 } else { old }),
            ),
        )
        .unwrap();
        assert_ne!(list(shown), keys(&Page::all()));
        assert_eq!(keys(&s.widget_order()), list(shown), "{order}");
        let (pages, every) = s.widgets();
        let turn: Vec<String> = list(shown)
            .into_iter()
            .filter(|k| {
                list(&on).contains(k)
                    || k == "intercom"
                    || (order == old_04 && (k == "radio" || k == "sounds"))
            })
            .collect();
        assert_eq!(keys(&pages), turn, "{order}");
        s.save_widgets(&pages, every);
        assert_eq!(keys(&s.widget_order()), list(shown), "saved again: {order}");
        assert_eq!(keys(&s.widgets().0), turn, "saved again: {order}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file of before several pages of a kind: its one list is the first page's, nothing to
/// do; a second page has its own list, its place, its name; removed, it leaves nothing.
#[test]
fn pages_of_a_kind_and_the_file_of_before() {
    use crate::ui::widgets::{Kind, Page};
    let dir = std::env::temp_dir().join(format!("home-companion-pages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
            &s.path,
            "[widgets]\nevery = 20\non = [\"quotes\", \"weather\"]\n\
             order = [\"next\", \"quotes\", \"weather\"]\n\
             seen = [\"next\", \"quotes\", \"weather\", \"cities\", \"shopping\", \"notes\", \"sensors\", \"check\", \"playing\", \"home\", \"custom\", \"radio\", \"sounds\", \"intercom\"]\n\
             sensors = [\"sensor.a\"]\n\
             [[widgets.quotes]]\nid = \"bitcoin\"\nname = \"Bitcoin\"\nsource = \"coingecko\"\n",
        )
        .unwrap();
    let q1: Page = Kind::Quotes.into();
    let q2 = Page::new(Kind::Quotes, 2);
    assert_eq!(s.widgets().0, [q1, Kind::Weather.into()]);
    assert_eq!(
        s.widget_order()[..3],
        [Kind::Next.into(), q1, Kind::Weather.into()]
    );
    assert_eq!(s.widget_order().len(), Kind::ALL.len());
    assert_eq!(s.quotes().get(1)[0].key(), "coingecko:bitcoin");
    assert_eq!(s.quotes().0.len(), 1);
    assert_eq!(s.sensors().get(1), ["sensor.a"]);
    assert_eq!(s.widget_ha().sensors, ["sensor.a"]);
    // A second markets' page: on, after the last one on, its own list.
    s.add_widget_page(q2, None, true);
    assert_eq!(s.widgets().0, [q1, Kind::Weather.into(), q2]);
    let o = s.widget_order();
    assert_eq!(o.iter().position(|p| *p == q2), Some(3));
    let q = |id: &str| crate::feeds::QuoteChoice {
        source: crate::feeds::Source::Yahoo,
        id: id.into(),
        name: id.into(),
    };
    s.save_quotes(2, &[q("AAPL"), q("GC=F")]);
    s.save_widget_name(q2, "  My\nstocks and more and more and more ");
    let names = s.widget_names();
    assert_eq!(names, [(q2, "My stocks and more and m".to_string())]);
    assert_eq!(s.quotes().get(2).len(), 2);
    assert_eq!(
        s.quotes().get(1).len(),
        1,
        "the first page's list untouched"
    );
    let text = std::fs::read_to_string(&s.path).unwrap();
    assert!(text.contains("[[widgets.quotes-2]]"), "{text}");
    // A second sensors' page: the hub asks for both pages' sensors, once.
    let s2 = Page::new(Kind::Sensors, 2);
    s.add_widget_page(s2, Some(0), false);
    s.save_sensors(2, &["sensor.b".into(), "sensor.a".into()]);
    assert_eq!(s.widget_order()[0], s2);
    assert!(!s.widgets().0.contains(&s2));
    assert_eq!(s.widget_ha().sensors, ["sensor.a", "sensor.b"]);
    // A list or a name of a page not in the turn is not read.
    s.save_widgets_keys(|t| {
        t.insert("cities-3".into(), toml::Value::Array(Vec::new()));
    });
    assert_eq!(s.cities().0.len(), 1);
    // Removed: its place, its list, its name gone; the first page is never removed.
    s.remove_widget_page(q2);
    s.remove_widget_page(q1);
    assert!(!s.widget_order().contains(&q2) && s.widget_order().contains(&q1));
    assert!(s.widget_names().is_empty());
    assert_eq!(s.quotes().0.len(), 1);
    let text = std::fs::read_to_string(&s.path).unwrap();
    assert!(!text.contains("quotes-2"), "{text}");
    assert!(text.contains("coingecko"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_and_reads_back() {
    let dir = std::env::temp_dir().join(format!("home-companion-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    assert_eq!(s.language(), None);
    s.save_language("it");
    assert_eq!(s.language().as_deref(), Some("it"));
    assert_eq!(s.volume(), None);
    s.save_volume(35);
    assert_eq!(s.volume(), Some(35));
    assert_eq!(s.language().as_deref(), Some("it"));
    s.save_language("en");
    assert_eq!(s.volume(), Some(35));
    assert_eq!(s.casa_home_button(), None);
    s.save_casa_home_button("left", 300.4);
    assert_eq!(s.casa_home_button(), Some(("left".into(), 300.0)));
    assert_eq!(s.volume(), Some(35));
    assert_eq!(s.language().as_deref(), Some("en"));
    s.save_volume(40);
    assert_eq!(s.casa_home_button(), Some(("left".into(), 300.0)));
    assert!(!s.home_compact(), "normal by default");
    s.save_home_compact(true);
    assert!(s.home_compact());
    assert_eq!(
        s.wake_sensitivity(),
        WakeSensitivity::Normal,
        "normal by default"
    );
    s.save_wake_sensitivity(WakeSensitivity::More);
    assert_eq!(s.wake_sensitivity(), WakeSensitivity::More);
    assert!(s.home_compact(), "the other keys stay");
    assert_eq!(s.listen_sound(), ListenSound::Auto, "automatic by default");
    s.save_listen_sound(ListenSound::Never);
    assert_eq!(s.listen_sound(), ListenSound::Never);
    assert_eq!(s.night(), (true, 23, 7));
    s.save_night(false, 22, 6);
    assert_eq!(s.night(), (false, 22, 6));
    assert!(s.keep_conversations());
    s.save_keep_conversations(false);
    assert!(!s.keep_conversations());
    assert!(s.memory(), "on by default");
    s.save_memory(false);
    assert!(!s.memory());
    s.save_memory(true);
    assert!(s.memory());
    assert!(!s.conversation_mode(), "off by default");
    s.save_conversation_mode(true);
    assert!(s.conversation_mode());
    assert_eq!(s.conversation_max(), 3, "three by default");
    s.save_conversation_max(5);
    assert_eq!(s.conversation_max(), 5);
    s.save_conversation_max(0);
    assert_eq!(s.conversation_max(), 3, "out of range: the default");
    assert!(!s.keep_conversations(), "the other keys stay");
    assert!(!s.setup_later());
    s.save_setup_later();
    assert!(s.setup_later());
    assert_eq!(s.volume(), Some(40));
    std::fs::write(&s.path, "volume = 300\n").unwrap();
    assert_eq!(s.volume(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_board_is_written_whole_and_read_back() {
    use crate::ui::board::{Board, Canvas, Tile, TileKind};
    let dir = std::env::temp_dir().join(format!(
        "home-companion-settings-board-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    assert_eq!(s.board_path(), dir.join("board.json"));
    assert_eq!(s.board(), Board::default(), "missing: empty");
    let b = Board {
        pages: vec![Canvas {
            id: "p1".into(),
            name: "Living room".into(),
            tiles: vec![Tile {
                x: 0,
                y: 0,
                w: 2,
                h: 1,
                kind: TileKind::Button,
                entity_id: "light.living_room".into(),
                name: String::new(),
                icon: String::new(),
                confirm: None,
                service: None,
                service_data: None,
            }],
        }],
        ..Default::default()
    };
    s.save_board(&b).unwrap();
    assert_eq!(s.board(), b);
    assert!(!dir.join("board.json.new").exists(), "renamed into place");
    // A tile that cannot stay goes; the rest stays.
    let mut bad = b.clone();
    bad.pages[0].tiles.push(Tile {
        entity_id: "lock.front".into(),
        x: 2,
        ..b.pages[0].tiles[0].clone()
    });
    s.save_board(&bad).unwrap();
    assert_eq!(s.board(), b);
    std::fs::write(s.board_path(), "{ not json").unwrap();
    assert_eq!(s.board(), Board::default(), "broken: empty");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lists_and_calendars_round_trip() {
    let dir = std::env::temp_dir().join(format!(
        "home-companion-settings-lists-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    assert!(s.lists().is_empty() && s.calendars().is_empty());
    s.save_lists(&["todo.shopping".into(), "todo.bring".into()]);
    s.save_calendars(&["calendar.family".into()]);
    s.save_language("it");
    assert_eq!(s.lists(), ["todo.shopping", "todo.bring"]);
    assert_eq!(s.calendars(), ["calendar.family"]);
    s.save_lists(&[]);
    assert!(s.lists().is_empty());
    assert_eq!(s.assistant(), Default::default());
    let c = crate::ha::setup::Choice {
        ai: "01ENTRY".into(),
        stt: "stt.example".into(),
        tts: String::new(),
        voice: "cedar".into(),
        ..Default::default()
    };
    s.save_assistant(&c);
    assert_eq!(s.assistant(), c);
    let other = crate::ha::setup::Choice {
        assistant: "01PIPELINE".into(),
        ..c.clone()
    };
    s.save_assistant(&other);
    assert_eq!(s.assistant(), other);
    s.forget_assistant();
    assert_eq!(s.assistant(), c, "the rest stays");
    assert_eq!(s.lists(), Vec::<String>::new());
    assert_eq!(s.calendars(), ["calendar.family"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saved_url_and_resolution() {
    let dir = std::env::temp_dir().join(format!(
        "home-companion-settings-url-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let s = Settings::in_dir(&dir);
    assert_eq!(s.ha_url(), None);
    s.save_volume(30);
    s.save_ha_url("http://ha.example:8123").unwrap();
    assert_eq!(s.ha_url().as_deref(), Some("http://ha.example:8123"));
    assert_eq!(s.volume(), Some(30));

    let some = |v: &str| Some(v.to_string());
    // Nothing anywhere: both still to ask.
    assert_eq!(resolve("", None, "", None), (None, String::new()));
    // An old install: the configuration's language, no settings.
    assert_eq!(resolve("it", None, "", None).0, some("it"));
    // The screen's language wins over the configuration's.
    assert_eq!(resolve("it", some("en"), "", None).0, some("en"));
    assert_eq!(resolve("", some(""), "", None).0, None);
    // The configuration's address wins; the saved one fills an empty configuration.
    assert_eq!(
        resolve(
            "",
            None,
            "http://192.0.2.10:8123",
            some("http://192.0.2.11:8123")
        )
        .1,
        "http://192.0.2.10:8123"
    );
    assert_eq!(
        resolve("", None, "", some("http://192.0.2.11:8123")).1,
        "http://192.0.2.11:8123"
    );

    let mut cfg = crate::config::Config::default();
    cfg.character.language = String::new();
    cfg.home_assistant.url = String::new();
    assert_eq!(
        apply(&mut cfg, &s),
        FirstStart {
            language: true,
            home_assistant: false,
            pick: true
        }
    );
    assert_eq!(cfg.character.language, locale::DEFAULT);
    assert_eq!(cfg.home_assistant.url, "http://ha.example:8123");
    s.save_language("it");
    let mut cfg = crate::config::Config::default();
    cfg.home_assistant.url = "http://192.0.2.10:8123".into();
    assert_eq!(
        apply(&mut cfg, &s),
        FirstStart {
            language: false,
            home_assistant: false,
            pick: false
        }
    );
    assert_eq!(cfg.character.language, "it");
    assert_eq!(cfg.home_assistant.url, "http://192.0.2.10:8123");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `[sounds]`: order and levels round-trip; what this body does not know (a key of
/// `[sounds]`, a level, a sound in the order) is kept; a level out of range is left out.
#[test]
fn sounds_round_trip_keeping_what_is_unknown() {
    let dir = std::env::temp_dir().join(format!("home-companion-sounds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = Settings::in_dir(&dir);
    assert!(s.sounds_order().is_empty() && s.sounds_levels().is_empty());
    std::fs::write(
            &s.path,
            "volume = 40\n[sounds]\nfuture = \"kept\"\norder = [\"city\", \"rain\"]\n[sounds.levels]\ncity = 30\nrain = 200\nwind = \"loud\"\n",
        )
        .unwrap();
    assert_eq!(s.sounds_order(), ["city", "rain"]);
    assert!(
        !s.sounds_levels().contains_key("rain"),
        "200 is not a level"
    );
    assert_eq!(s.sounds_levels()["city"], 30);
    let levels = std::collections::HashMap::from([("rain", 70u8), ("wind", 20)]);
    assert!(s.save_sounds(&["wind", "rain"], &levels));
    assert_eq!(s.sounds_order(), ["wind", "rain", "city"]);
    let l = s.sounds_levels();
    assert_eq!((l["rain"], l["wind"], l["city"]), (70, 20, 30));
    let t = s.table().unwrap();
    assert_eq!(t["volume"].as_integer(), Some(40));
    assert_eq!(t["sounds"]["future"].as_str(), Some("kept"));
    let _ = std::fs::remove_dir_all(&dir);
}

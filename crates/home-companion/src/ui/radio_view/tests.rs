// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

fn t(k: &str) -> String {
    match k {
        "radio_kbps" => "{n} kbps",
        "radio_genre_jazz" => "Jazz",
        "radio_genre_lofi" => "Lo-fi",
        "radio_genre_classical" => "Classical",
        "radio_on_air" => "On air",
        "radio_paused" => "Paused",
        "radio_connecting" => "Connecting…",
        "radio_reconnecting" => "Reconnecting…",
        "radio_unreachable" => "Not reachable",
        "radio_unsupported" => "Format not supported",
        "widgets_tile" => "{n} on the home",
        "widgets_tile_off" => "None on the home",
        "radio_tile_on_air" => "Radio on air",
        "radio_tile_paused" => "Radio paused",
        "radio_tile_failed" => "Radio not reachable",
        "radio_and_more" => "{name} and {n} more",
        "widget_radio_invite" => "Choose a station",
        "widget_radio_invite_text" => "Tap here",
        "radio_favourites" => "Favourites",
        "radio_your_country" => "Your country",
        "radio_popular" => "Popular",
        _ => k,
    }
    .to_string()
}

fn st(name: &str, tags: &[&str], codec: &str, bitrate: u32) -> Station {
    Station {
        uuid: String::new(),
        name: name.into(),
        url: format!("https://radio.example/{}", name.len()),
        codec: codec.into(),
        bitrate,
        tags: tags.iter().map(|s| s.to_string()).collect(),
        country: String::new(),
    }
}

fn status(state: PlayState, title: &str, artist: &str) -> Status {
    Status {
        station: st("Jazz 24", &["jazz"], "MP3", 128),
        state,
        artist: artist.into(),
        title: title.into(),
        news: false,
        from: None,
    }
}

#[test]
fn initials_of_names() {
    for (name, want) in [
        ("Lofi Beats", "LB"),
        ("Rock Tower", "RT"),
        ("sala classica", "SC"),
        ("Jazz 24", "J24"),
        ("Notizie 24", "N24"),
        ("Radio 1000", "RA"),
        ("Jazz", "JA"),
        ("  ", ""),
        ("101.5", "101"),
        ("Öko-Welle", "ÖW"),
        ("straße", "ST"),
        // Not in the screen's fonts: the icon instead.
        ("Радио Рекорд", ""),
    ] {
        assert_eq!(initials(name), want, "{name}");
    }
    // What they would be with fonts for them.
    for (name, want) in [
        ("Радио Рекорд", "РР"),
        ("Ελληνικό Ράδιο", "ΕΡ"),
        ("爵士电台", "爵"),
        ("ラジオ 日本", "ラ"),
    ] {
        assert_eq!(initials_of(name), want, "{name}");
    }
    // Never more than three characters ("ß" upper-cases to "SS").
    assert!(initials("ßa ßb").chars().count() <= 3);
}

#[test]
fn genres_and_lines() {
    let s = st("Smooth Corner", &["jazz", "lounge", "bar"], "MP3", 192);
    assert_eq!(genre_text(&s, &t), "Jazz, lounge");
    assert_eq!(row_line(&s, &t), "Jazz, lounge · 192 kbps");
    assert_eq!(detail_line(&s, &t), "Jazz, lounge · MP3 192 kbps");
    let lofi = st("Lofi Beats", &["lo-fi", "chillhop"], "AAC", 0);
    assert_eq!(genre_text(&lofi, &t), "Lo-fi, chillhop");
    assert_eq!(row_line(&lofi, &t), "Lo-fi, chillhop");
    assert_eq!(detail_line(&lofi, &t), "Lo-fi, chillhop · AAC");
    let bare = st("Bare", &[], "", 0);
    assert_eq!(row_line(&bare, &t), "");
    assert_eq!(detail_line(&bare, &t), "");
    // A tag twice (once as the known genre's word) is said once.
    assert_eq!(genre_text(&st("x", &["jazz", "Jazz"], "", 0), &t), "Jazz");
}

#[test]
fn what_the_state_says() {
    let s = status(PlayState::Playing, "Blue in Green", "Miles Davis");
    assert_eq!(subtitle(&s, &t), "Blue in Green · Miles Davis");
    assert_eq!(aside(&s, &t), "On air");
    assert_eq!(state_key(&s), "playing");
    assert_eq!(subtitle(&status(PlayState::Playing, "", ""), &t), "");
    let c = status(PlayState::Connecting { attempt: 0 }, "x", "y");
    assert_eq!(subtitle(&c, &t), "Connecting…");
    assert_eq!(state_key(&c), "connecting");
    let r = status(PlayState::Connecting { attempt: 2 }, "", "");
    assert_eq!(subtitle(&r, &t), "Reconnecting…");
    let p = status(PlayState::Paused, "", "");
    assert_eq!(subtitle(&p, &t), "Paused");
    assert_eq!(aside(&p, &t), "Paused");
    let f = status(PlayState::Failed(Failure::Http(404)), "", "");
    assert_eq!(subtitle(&f, &t), "Not reachable");
    assert_eq!(state_key(&f), "failed");
    let u = status(
        PlayState::Failed(Failure::Unsupported("HE-AAC".into())),
        "",
        "",
    );
    assert_eq!(subtitle(&u, &t), "Format not supported");
}

#[test]
fn the_widgets_source_marks_what_plays() {
    let favs = vec![
        st("Jazz 24", &["jazz"], "MP3", 128),
        st("Lofi Beats", &[], "", 0),
    ];
    let s = status(PlayState::Playing, "Blue in Green", "");
    let src = source(Some(&s), &favs, &t);
    let live = src.live.unwrap();
    assert_eq!((live.left.as_str(), live.text.as_str()), ("J24", "Jazz 24"));
    assert_eq!(
        (live.right.as_str(), live.note.as_str()),
        ("Blue in Green", "playing")
    );
    assert_eq!(src.aside, "On air");
    assert_eq!(
        src.favourites.iter().map(|r| r.trend).collect::<Vec<_>>(),
        [1, 0]
    );
    assert_eq!(src.favourites[1].key, favs[1].key());
    let off = source(None, &favs, &t);
    assert!(off.live.is_none() && off.aside.is_empty());
    assert!(off.favourites.iter().all(|r| r.trend == 0));
}

#[test]
fn the_tile_and_the_hint() {
    let s = status(PlayState::Playing, "", "");
    assert_eq!(tile_line(5, Some(&s), &t), "5 on the home · Radio on air");
    assert_eq!(tile_line(5, None, &t), "5 on the home");
    assert_eq!(tile_line(0, None, &t), "None on the home");
    let p = status(PlayState::Paused, "", "");
    assert_eq!(tile_line(2, Some(&p), &t), "2 on the home · Radio paused");
    let favs: Vec<Station> = (0..6).map(|i| st(&format!("S{i}"), &[], "", 0)).collect();
    assert_eq!(favourites_hint(&favs, &t), "S0 and 5 more");
    assert_eq!(favourites_hint(&favs[..1], &t), "S0");
    assert_eq!(favourites_hint(&[], &t), "Choose a station · Tap here");
}

#[test]
fn the_country_from_the_locale_or_the_zone() {
    let tab = "# comment\nIT\t+4154+01229\tEurope/Rome\nAT\t+4813+01620\tEurope/Vienna\n\
                   US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n";
    // The zone first: an image built with en_US.UTF-8 in Italy is in Italy.
    assert_eq!(
        country_of(Some("en_US.UTF-8"), Some("Europe/Rome"), tab).as_deref(),
        Some("IT")
    );
    // No zone, or one with no country (UTC): the locale's region.
    assert_eq!(
        country_of(Some("de_AT.UTF-8"), Some("Etc/UTC"), tab).as_deref(),
        Some("AT")
    );
    assert_eq!(country_of(Some("pt-br"), None, tab).as_deref(), Some("BR"));
    // C.UTF-8 and a bare language say nothing: the zone does.
    assert_eq!(
        country_of(Some("C.UTF-8"), Some("Europe/Rome"), tab).as_deref(),
        Some("IT")
    );
    assert_eq!(
        country_of(Some("it"), Some(":America/New_York"), tab).as_deref(),
        Some("US")
    );
    assert_eq!(country_of(None, Some("Etc/UTC"), tab), None);
    assert_eq!(country_of(None, None, tab), None);
    assert_eq!(country_of(None, Some("Europe/Rome"), ""), None);
    assert_eq!(
        zone_of_link("/usr/share/zoneinfo/Europe/Rome").as_deref(),
        Some("Europe/Rome")
    );
    assert_eq!(zone_of_link("/etc/foo"), None);
}

#[test]
fn the_chips() {
    let c = cats(Some("IT"));
    assert_eq!(c[0], Cat::Favourites);
    assert_eq!(c[1], Cat::Country("IT".into()));
    assert_eq!(c.len(), 2 + GENRES.len());
    assert_eq!(c[1].query(), Some(Query::Country("IT".into())));
    assert_eq!(c[2].query(), Some(Query::Tag("jazz".into())));
    assert_eq!(c[0].query(), None);
    let none = cats(None);
    assert_eq!(none[1], Cat::Popular);
    assert_eq!(none[1].query(), Some(Query::Top));
    assert_eq!(none[1].label(&t), "Popular");
    assert_eq!(c[1].label(&t), "Your country");
    assert_eq!(c[3].label(&t), "Lo-fi");
}

#[test]
fn stale_answers_are_dropped() {
    let t0 = Instant::now();
    let mut l = StationList::new(cats(Some("IT")));
    assert_eq!(l.choose(0, t0), None);
    assert_eq!(l.state, ListState::Ready);
    let Some(crate::radio::Command::Search {
        request: r1,
        query,
        limit,
    }) = l.choose(2, t0)
    else {
        panic!("no request");
    };
    assert_eq!((query, limit), (Query::Tag("jazz".into()), LIST_LIMIT));
    assert_eq!(l.state, ListState::Loading);
    let Some(crate::radio::Command::Search { request: r2, .. }) = l.choose(3, t0) else {
        panic!("no request");
    };
    assert!(r2 > r1);
    // The jazz list comes late: dropped, the lo-fi one is still awaited.
    assert!(!l.answer(r1, &Ok(vec![st("Late", &[], "", 0)]), t0));
    assert_eq!(l.state, ListState::Loading);
    assert!(l.answer(r2, &Ok(vec![st("Lofi Beats", &[], "", 0)]), t0));
    assert_eq!((l.state, l.rows.len()), (ListState::Ready, 1));
    // Twice the same answer: the second is stale.
    assert!(!l.answer(r2, &Ok(vec![]), t0));
    // Back to lo-fi within the freshness: the list at once, nothing asked.
    assert!(l.choose(3, t0 + Duration::from_secs(60)).is_none());
    assert_eq!(l.rows[0].name, "Lofi Beats");
    // Later: asked again.
    assert!(l.choose(3, t0 + LIST_FRESH).is_some());
}

#[test]
fn offline_empty_and_retry() {
    let t0 = Instant::now();
    let mut l = StationList::new(cats(None));
    let Some(crate::radio::Command::Search { request, query, .. }) = l.choose(1, t0) else {
        panic!();
    };
    assert_eq!(query, Query::Top);
    assert!(l.answer(request, &Err(DirError::Unreachable("no route".into())), t0));
    assert_eq!(l.state, ListState::Offline);
    let Some(crate::radio::Command::Search { request, .. }) = l.retry() else {
        panic!();
    };
    assert_eq!(l.state, ListState::Loading);
    assert!(l.answer(request, &Ok(vec![]), t0));
    assert_eq!(l.state, ListState::Empty);
    let Some(crate::radio::Command::Search { request, .. }) = l.retry() else {
        panic!();
    };
    assert!(l.answer(request, &Err(DirError::Busy), t0));
    assert_eq!(l.state, ListState::Failed);
    // The favourites' chip has nothing to retry.
    l.choose(0, t0);
    assert!(l.retry().is_none());
}

#[test]
fn the_radio_page() {
    let favs = vec![
        st("Jazz 24", &["jazz"], "MP3", 128),
        st("Lofi Beats", &["lofi"], "AAC", 96),
    ];
    let on = status(PlayState::Playing, "Blue in Green", "Miles Davis");
    let p = radio_page(Some(&on), None, &favs, &t);
    assert!(!p.empty && p.sounding);
    assert_eq!(p.now.name, "Jazz 24");
    assert!(p.now.playing && p.now.favourite);
    assert_eq!(p.subtitle, "Blue in Green · Miles Davis");
    assert_eq!(p.detail, "Jazz · MP3 128 kbps");
    assert_eq!(p.bar, "radio · Jazz 24");
    assert_eq!(p.state, "playing");
    assert!(p.favourites[0].playing && !p.favourites[1].playing);
    assert_eq!(p.favourites[1].detail, "Lo-fi");
    // Off: the last station (else the first favourite), ready to play.
    let last = st("Swing Avenue", &["swing"], "MP3", 64);
    let p = radio_page(None, Some(&last), &favs, &t);
    assert_eq!(
        (p.now.name.as_str(), p.state.as_str(), p.sounding),
        ("Swing Avenue", "off", false)
    );
    assert!(!p.now.favourite && p.subtitle.is_empty());
    assert_eq!(radio_page(None, None, &favs, &t).now.name, "Jazz 24");
    let p = radio_page(None, None, &[], &t);
    assert!(p.empty && p.favourites.is_empty());
    // Six favourites at most.
    let many: Vec<Station> = (0..9).map(|i| st(&format!("S{i}"), &[], "", 0)).collect();
    assert_eq!(
        radio_page(None, None, &many, &t).favourites.len(),
        PAGE_FAVOURITES
    );
}

#[test]
fn the_stations_page() {
    let favs = vec![st("Jazz 24", &["jazz"], "MP3", 128)];
    let mut l = StationList::new(cats(Some("IT")));
    let now = Instant::now();
    let p = l.page(None, &favs, &t);
    assert_eq!(p.chips[0], "Favourites");
    assert_eq!(p.chips[1], "Your country");
    assert_eq!((p.state.as_str(), p.rows.len()), ("ready", 1));
    assert!(p.rows[0].favourite);
    assert_eq!(l.page(None, &[], &t).state, "empty-favourites");
    let Some(crate::radio::Command::Search { request, .. }) = l.choose(2, now) else {
        panic!()
    };
    assert_eq!(l.page(None, &favs, &t).state, "loading");
    let came = vec![
        st("Smooth Corner", &["jazz", "lounge"], "MP3", 192),
        favs[0].clone(),
    ];
    assert!(l.answer(request, &Ok(came), now));
    let on = status(PlayState::Playing, "", "");
    let p = l.page(Some(&on), &favs, &t);
    assert_eq!(p.rows[0].detail, "Jazz, lounge · 192 kbps");
    assert!(!p.rows[0].favourite && p.rows[1].favourite && p.rows[1].playing);
    assert_eq!(l.station(0, &favs).unwrap().name, "Smooth Corner");
    l.choose(0, now);
    assert_eq!(l.station(0, &favs).unwrap().name, "Jazz 24");
}

#[test]
fn the_longest_word_of_a_name() {
    for (name, word) in [
        ("The Smooth Hour", "Smooth"),
        ("Deutschlandfunk Kultur", "Deutschlandfunk"),
        ("Radio-Canada 1", "Canada"),
        ("\u{6771}\u{4eac}FM Jazz", "Jazz"),
        ("", ""),
    ] {
        assert_eq!(longest_word(name), word, "{name}");
    }
}

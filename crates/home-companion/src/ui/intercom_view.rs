// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The intercom's page of the widget, pure: the other rooms of the house, each with a button to
//! call it and one to leave it a message by voice, "Tell everyone", and the last message
//! received with its voice again and an answer. What it shows is the core's
//! [`Home`](crate::intercom::Home), what it asks a [`Press`].

use super::widgets::WidgetRow;
use crate::intercom::{Home, Press};

/// Rooms on the page: two a row, one row less under the last message.
pub const ROOMS: usize = 6;
pub const ROOMS_WITH_MESSAGE: usize = 4;
/// The `note` of the one row that says that nobody else is there.
pub const ALONE: &str = "alone";

/// What the widget's page is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IntercomSource {
    pub title: String,
    /// The other rooms: `key` and `text` the name. None there: one row, `note` [`ALONE`].
    pub rooms: Vec<WidgetRow>,
    /// The last message: `text` who it is from, `right` when, `note` "new" when it was not
    /// heard yet, `trend` 1 when its voice is kept.
    pub last: Option<WidgetRow>,
    /// One line: the last message, else the only room, else how many there are.
    pub line: WidgetRow,
    /// The rows are more than the page holds: which ones, "{a}-{b} of {n}".
    pub window: String,
}

/// The page (None: the rooms are not known yet). `time`: a unix time as "14:25".
pub fn source(
    h: &Home,
    time: &dyn Fn(i64) -> String,
    t: &dyn Fn(&str) -> String,
) -> Option<IntercomSource> {
    let title = t("widget_intercom");
    let names = h.rooms.as_ref()?;
    let rooms: Vec<WidgetRow> = if names.is_empty() {
        vec![WidgetRow {
            text: t("intercom_alone"),
            right: t("intercom_alone_text"),
            note: ALONE.into(),
            ..Default::default()
        }]
    } else {
        names
            .iter()
            .map(|n| WidgetRow {
                key: n.clone(),
                text: n.clone(),
                ..Default::default()
            })
            .collect()
    };
    let last = h.last.as_ref().map(|m| WidgetRow {
        text: t("intercom_message_from").replace("{name}", &m.from),
        right: if m.heard {
            time(m.at)
        } else {
            format!("{} · {}", time(m.at), t("intercom_new"))
        },
        note: if m.heard { String::new() } else { "new".into() },
        trend: m.voice as i8,
        ..Default::default()
    });
    let line = match (&last, names.len()) {
        (Some(m), _) => m.clone(),
        (None, 0 | 1) => rooms[0].clone(),
        (None, n) => WidgetRow {
            text: title.clone(),
            right: t("intercom_rooms").replace("{n}", &n.to_string()),
            ..Default::default()
        },
    };
    Some(IntercomSource {
        title,
        rooms,
        last,
        line,
        window: t("widget_window"),
    })
}

/// A button of the page: ("call", room), ("message", room), ("all", ""), ("listen", ""),
/// ("reply", "").
pub fn press(action: &str, room: &str) -> Option<Press> {
    Some(match action {
        "call" => Press::Call(room.to_string()),
        "message" => Press::Message(room.to_string()),
        "all" => Press::All,
        "listen" => Press::Listen,
        "reply" => Press::Reply,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intercom::LastMessage;

    fn t(k: &str) -> String {
        match k {
            "intercom_message_from" => "Message from {name}",
            "intercom_rooms" => "{n} rooms",
            k => k,
        }
        .to_string()
    }

    fn home(rooms: &[&str], last: Option<bool>) -> Home {
        Home {
            rooms: Some(rooms.iter().map(|r| r.to_string()).collect()),
            last: last.map(|heard| LastMessage {
                from: "Kitchen".into(),
                at: 0,
                heard,
                voice: true,
            }),
        }
    }

    #[test]
    fn the_page_says_who_is_there() {
        let of = |h: &Home| source(h, &|_| "14:25".into(), &t);
        assert_eq!(of(&Home::default()), None, "the rooms are not known yet");
        let none = of(&home(&[], None)).unwrap();
        assert_eq!((none.rooms.len(), &none.rooms[0].note[..]), (1, ALONE));
        assert_eq!(none.line.note, ALONE);
        let one = of(&home(&["Kitchen"], None)).unwrap();
        assert_eq!(one.line.key, "Kitchen", "its buttons fit in one line");
        let two = of(&home(&["Kitchen", "Office"], None)).unwrap();
        assert_eq!((&two.line.key[..], &two.line.right[..]), ("", "2 rooms"));
        let m = of(&home(&["Kitchen"], Some(true))).unwrap();
        let row = m.last.unwrap();
        assert_eq!(
            (&row.text[..], &row.right[..]),
            ("Message from Kitchen", "14:25")
        );
        assert_eq!((row.trend, &row.note[..]), (1, ""));
        let m = of(&home(&["Kitchen"], Some(false))).unwrap();
        assert_eq!(m.line.right, "14:25 · intercom_new");
        assert_eq!(m.line.note, "new");
        // A message, and its room switched off since: it can still be heard and answered.
        assert!(of(&home(&[], Some(true))).unwrap().last.is_some());
    }

    #[test]
    fn every_button_asks_something() {
        assert_eq!(
            press("call", "Kitchen"),
            Some(Press::Call("Kitchen".into()))
        );
        assert_eq!(press("message", "a"), Some(Press::Message("a".into())));
        assert_eq!(press("all", ""), Some(Press::All));
        assert_eq!(press("listen", ""), Some(Press::Listen));
        assert_eq!(press("reply", ""), Some(Press::Reply));
        assert_eq!(press("dance", ""), None);
    }
}

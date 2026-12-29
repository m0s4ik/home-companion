// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

fn tmp() -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!(
            "home-companion-brain-mem-{}-{}",
            std::process::id(),
            now()
        ))
        .join(format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn new<'a>(text: &'a str, kind: Kind, status: &'a str, origin: &'a str) -> NewFact<'a> {
    NewFact {
        text,
        kind,
        importance: 5,
        origin,
        status,
        quote: None,
        session: None,
    }
}

fn status_of(m: &Memory, id: i64) -> (String, bool) {
    m.db.query_row(
        "SELECT status, invalid IS NULL FROM facts WHERE id = ?1",
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

#[test]
fn query_stems_and_stopwords() {
    assert_eq!(fts_query("che ore sono"), Some("\"ore\"*".into()));
    let q = fts_query("Cosa ti avevo detto del dentista?").unwrap();
    assert_eq!(q, "\"dentis\"*");
    assert_eq!(fts_query("e o ma"), None);
}

#[test]
fn facts_recall_update_and_forget() {
    let d = tmp();
    let m = Memory::open(&d).unwrap();
    let a = m
        .add_fact("Marco va dal dentista ogni martedì", "routine", 7, None)
        .unwrap();
    m.add_fact("La caldaia è in cantina", "house", 4, None)
        .unwrap();
    let r = m.recall("quando ho il dentista?", 5, true).unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].id, a);
    // Inflections: "dentisti" still finds "dentista" through the stem.
    assert_eq!(m.recall("i dentisti", 5, false).unwrap().len(), 1);
    m.update_fact(a, "Marco va dal dentista ogni mercoledì")
        .unwrap();
    assert!(
        m.recall("dentista", 5, false).unwrap()[0]
            .text
            .contains("mercoledì")
    );
    m.invalidate(a).unwrap();
    assert!(m.recall("dentista", 5, false).unwrap().is_empty());
    let rev = m.facts_rev();
    m.forget_all().unwrap();
    assert_eq!(m.count_facts(), 0);
    assert!(m.facts_rev() > rev);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn sessions_gap_and_summaries() {
    let d = tmp();
    let m = Memory::open(&d).unwrap();
    let s1 = m.session(600, 1000).unwrap();
    m.add_exchange(s1, 1000, "ciao", "ciao Marco", "x", "timer", 10, (1, 1))
        .unwrap();
    assert_eq!(m.exchanges_of(s1).unwrap()[0].tools, "timer");
    assert_eq!(m.session(600, 1300).unwrap(), s1);
    assert_eq!(m.sessions_to_close(600, 1300).unwrap(), Vec::<i64>::new());
    assert_eq!(m.sessions_to_close(600, 1700).unwrap(), vec![s1]);
    m.close_session(s1, "Marco ha chiesto della caldaia")
        .unwrap();
    let s2 = m.session(600, 1700).unwrap();
    assert_ne!(s1, s2);
    assert_eq!(m.recall_sessions("caldaia", 3).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

/// A version 0 database (before 0.3) with the device's eight facts of 14/11 (the name, the
/// rooms and the shopping items replaced), written 60 days ago.
fn legacy_db(d: &Path) {
    std::fs::create_dir_all(d).unwrap();
    let db = Connection::open(d.join("brain.db")).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch("ALTER TABLE facts ADD COLUMN updated INTEGER")
        .unwrap();
    let rows: [(i64, &str, &str, Option<i64>); 8] = [
        (
            1,
            "Il 2026-11-08 l'utente ha segnalato un problema di permessi con la lampada della cucina, che ha ripreso a funzionare regolarmente il 2026-11-09.",
            "house",
            Some(1794277816),
        ),
        (
            2,
            "Il 2026-11-09 è stato risolto l'errore di sincronizzazione delle luci della cucina, che ora funzionano correttamente dopo la segnalazione di problemi di permessi avvenuta il 2026-11-08.",
            "house",
            Some(1794277816),
        ),
        (3, "L'utente si chiama Mario R.", "fact", None),
        (
            4,
            "Il 9 novembre 2026 l'utente ha confermato la chiusura della tapparella del soggiorno, ha spostato la tapparella al 10% il 13 novembre 2026 e non ha confermato di volerla chiudere il 11 novembre 2026.",
            "house",
            None,
        ),
        (
            5,
            "La lista della spesa dell'utente ora include pane, farina, latte e mele.",
            "house",
            None,
        ),
        (
            6,
            "Il 9 novembre 2026 è stato risolto un problema di permessi con la lampada della cucina e l'errore di sincronizzazione delle luci, che ora funzionano correttamente.",
            "house",
            None,
        ),
        (
            7,
            "L'utente ha aggiunto rotoloni alla lista della spesa il 13 novembre 2026.",
            "preference",
            None,
        ),
        (
            8,
            "L'utente vuole essere ricordato di controllare il forno.",
            "commitment",
            None,
        ),
    ];
    for (id, text, kind, invalid) in rows {
        db.execute(
                "INSERT INTO facts(id, text, kind, importance, created, invalid) VALUES (?1, ?2, ?3, 5, ?5, ?4)",
                params![id, text, kind, invalid, now() - 60 * 86400],
            )
            .unwrap();
    }
}

#[test]
fn m1_migration_of_the_device_snapshot() {
    let d = tmp();
    legacy_db(&d);
    let m = Memory::open(&d).unwrap();
    let alive: Vec<(i64, String)> = {
        let mut st =
            m.db.prepare("SELECT id, status FROM facts WHERE invalid IS NULL ORDER BY id")
                .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(
        alive,
        vec![(3, "candidate".to_string()), (5, "candidate".to_string())]
    );
    let v: i64 =
        m.db.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
    assert_eq!(v, 1);
    assert_eq!(m.context(1500).unwrap(), (String::new(), 0, 0));
    assert_eq!(m.count_facts(), 0);
    assert_eq!(m.list_candidates(20).unwrap().len(), 2);
    // M4: the 30 days start at the upgrade (the facts were written 60 days ago).
    assert_eq!(m.expire(now(), 30, 200).unwrap(), 0);
    // Candidates are not recalled.
    assert!(m.recall("Mario", 5, false).unwrap().is_empty());
    drop(m);
    // Opening again changes nothing.
    let m = Memory::open(&d).unwrap();
    assert_eq!(m.list_candidates(20).unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn m2_blocks_become_facts() {
    let d = tmp();
    legacy_db(&d);
    std::fs::write(
        d.join("profile.md"),
        "- Si chiama Marco\n- Beve il caffè senza zucchero\n\n",
    )
    .unwrap();
    let m = Memory::open(&d).unwrap();
    let ctx = m.list_context().unwrap();
    assert_eq!(ctx.len(), 2);
    assert!(
        ctx.iter()
            .all(|f| f.origin == "explicit" && f.kind == "person")
    );
    assert!(!d.join("profile.md").exists());
    assert!(d.join("profile.md.migrated").exists());
    drop(m);
    let m = Memory::open(&d).unwrap();
    assert_eq!(m.list_context().unwrap().len(), 2);
    m.forget_all().unwrap();
    assert!(!d.join("profile.md.migrated").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn d2_dedupe_confirm_and_tombstones() {
    let d = tmp();
    let m = Memory::open(&d).unwrap();
    let t0 = now();
    let cand = new(
        "La vicina si chiama Greta",
        Kind::Person,
        "candidate",
        "inferred",
    );
    let Added::New(id) = m.add_checked(&cand, false, t0).unwrap() else {
        panic!()
    };
    // The same day: still a candidate.
    assert_eq!(m.add_checked(&cand, false, t0).unwrap(), Added::Same(id));
    assert_eq!(status_of(&m, id).0, "candidate");
    // Another day: active.
    assert_eq!(
        m.add_checked(
            &new(
                "La vicina di casa si chiama Greta",
                Kind::Person,
                "candidate",
                "inferred"
            ),
            false,
            t0 + 86400
        )
        .unwrap(),
        Added::Confirmed(id)
    );
    assert_eq!(status_of(&m, id), ("active".to_string(), true));
    // Rejected: not learned again, unless the user says it.
    m.reject_fact(id).unwrap();
    assert_eq!(status_of(&m, id), ("rejected".to_string(), false));
    assert_eq!(m.add_checked(&cand, false, t0).unwrap(), Added::Refused);
    let explicit = new(
        "La vicina si chiama Greta",
        Kind::Person,
        "active",
        "explicit",
    );
    let Added::New(again) = m.add_checked(&explicit, true, t0).unwrap() else {
        panic!()
    };
    assert_eq!(status_of(&m, again).0, "active");
    // S5: said plainly again, in more words: the new sentence replaces the old one.
    let richer = new(
        "La vicina di casa si chiama Greta Bianchi",
        Kind::Person,
        "active",
        "explicit",
    );
    assert_eq!(
        m.add_checked(&richer, true, t0).unwrap(),
        Added::Same(again)
    );
    let text: String =
        m.db.query_row(
            "SELECT text FROM facts WHERE id = ?1",
            params![again],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(text, "La vicina di casa si chiama Greta Bianchi");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn e1_expiry() {
    let d = tmp();
    let m = Memory::open(&d).unwrap();
    let t0 = now();
    let old = t0 - 31 * 86400;
    let Added::New(c) = m
        .add_checked(
            &new(
                "Il cane si chiama Fido",
                Kind::Person,
                "candidate",
                "inferred",
            ),
            false,
            old,
        )
        .unwrap()
    else {
        panic!()
    };
    let Added::New(e) = m
        .add_checked(
            &new(
                "Il gatto si chiama Neve",
                Kind::Person,
                "active",
                "explicit",
            ),
            true,
            old,
        )
        .unwrap()
    else {
        panic!()
    };
    let Added::New(i) = m
        .add_checked(
            &new("La caldaia è in cantina", Kind::House, "active", "inferred"),
            false,
            old,
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(m.expire(t0, 30, 200).unwrap(), 1);
    assert!(!status_of(&m, c).1);
    // Over the limit: the inferred one goes, never the user's own.
    assert_eq!(m.expire(t0, 30, 1).unwrap(), 1);
    assert!(!status_of(&m, i).1);
    assert_eq!(m.expire(t0, 30, 0).unwrap(), 0);
    assert!(status_of(&m, e).1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn y1_an_older_tidy_result_still_reads() {
    let r: TidyResult = serde_json::from_str(
        r#"{"at":1,"ok":true,"merged":2,"updated":1,"invalidated":0,"blocks":1,"skipped":""}"#,
    )
    .unwrap();
    assert_eq!(r.merged, 2);
    let r: TidyResult = serde_json::from_str(
        r#"{"at":1,"ok":true,"merged":0,"updated":0,"invalidated":0,"skipped":"x"}"#,
    )
    .unwrap();
    assert_eq!(r.blocks, 0);
}

#[test]
fn r1_recall_marks_only_when_asked() {
    let d = tmp();
    let m = Memory::open(&d).unwrap();
    let a = m
        .add_fact("Il gatto si chiama Neve", "person", 5, None)
        .unwrap();
    let recalls = |m: &Memory| -> i64 {
        m.db.query_row("SELECT recalls FROM facts WHERE id = ?1", params![a], |r| {
            r.get(0)
        })
        .unwrap()
    };
    m.recall("gatto", 5, false).unwrap();
    assert_eq!(recalls(&m), 0);
    m.recall("gatto", 5, true).unwrap();
    assert_eq!(recalls(&m), 1);
    let _ = std::fs::remove_dir_all(&d);
}

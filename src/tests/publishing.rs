use super::*;

fn publish_saved(data_dir: &Path) -> crate::Result<(Publication, PublishReport)> {
    let db = catalog::open_read_only(data_dir)?;
    let lineup = publication_lineup(&unpublished::load(&db)?)?;
    persist_publication(
        data_dir,
        lineup,
        open_source_guide(&db, data_dir)?,
        None,
        false,
    )
}

#[test]
fn copies_only_selected_programs_and_keeps_metadata() {
    let input = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><tv source=\"Caf\xe9\">\
        <programme start=\"20261130120000 +0000\" channel=\"one\"><title>Caf\xe9 &amp; News</title><category>News</category></programme>\
        <programme start=\"20261130120000 +0000\" channel=\"other\"><title>Unselected</title></programme></tv>";
    let selected = [(
        "one",
        vec![
            ProgramTarget {
                number: "201",
                category: None,
            },
            ProgramTarget {
                number: "402",
                category: Some("News"),
            },
        ],
    )]
    .into();
    let mut output = Vec::new();
    let result = copy_programs(&input[..], &mut output, &selected, &mut []).unwrap();
    assert_eq!(result.covered, HashSet::from(["201".into(), "402".into()]));
    assert_eq!(result.total, 2);
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("channel=\"201\""));
    assert!(output.contains("channel=\"402\""));
    assert!(output.contains("start=\"20261130120000 +0000\""));
    assert_eq!(
        output
            .matches("<title>Café &amp; News</title><category>News</category>")
            .count(),
        2
    );
    assert!(!output.contains("Unselected"));
}

#[test]
fn injects_plex_category_only_when_missing_and_preserves_on_refresh() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path();
    let connection = crate::catalog::init(path).unwrap();
    let revision = Uuid::new_v4().to_string();
    connection
        .execute(
            "INSERT INTO state (id, catalog_imported, guide_revision) VALUES (1, 1, ?1)",
            [&revision],
        )
        .unwrap();
    connection.execute_batch(
        "INSERT INTO source_channels VALUES ('g1', 1, 'Game 1', 'Sports', 'game 1', 's1', NULL, 'http://example/1');
         INSERT INTO source_channels VALUES ('g2', 2, 'Game 2', 'Sports', 'game 2', 's2', NULL, 'http://example/2');
         INSERT INTO guide_channels VALUES ('s1', 'Sports 1', 'sports 1', 's1'), ('s2', 'Sports 2', 'sports 2', 's2');",
    ).unwrap();
    fs::create_dir(path.join("guides")).unwrap();
    let archive = path.join("guides").join(format!("{revision}.xmltv"));
    fs::write(
        &archive,
        b"<tv>
            <programme channel=\"s1\"><title>Missing Cat</title></programme>
            <programme channel=\"s1\"><title>Other Cat</title><category>Live</category></programme>
            <programme channel=\"s1\"><title>Has Sports</title><category lang=\"en\"> sports </category></programme>
            <programme channel=\"s2\"><title>Retained Game</title></programme>
        </tv>",
    )
    .unwrap();
    crate::lineup::unpublished::save(
        path,
        serde_json::from_str(
            r#"{"groups":[{"id":"sports","name":"Sports","start_number":201,"entries":[
                {"id":"g1","category":"Sports"},
                {"id":"g2","category":"Sports"}
            ]}]}"#,
        )
        .unwrap(),
    )
    .unwrap();
    let (lineup, _) = publish_saved(path).unwrap();
    let programs_path = lineup.programs_path(path);
    let first = fs::read_to_string(&programs_path).unwrap();
    assert!(
        first.contains(
            "<title>Missing Cat</title><category lang=\"en\">Sports</category></programme>"
        )
    );
    assert!(
        first.contains("<title>Other Cat</title><category>Live</category><category lang=\"en\">Sports</category></programme>")
    );
    assert_eq!(
        first
            .matches(
                "<title>Has Sports</title><category lang=\"en\"> sports </category></programme>"
            )
            .count(),
        1
    );
    assert!(first.contains(
        "<title>Retained Game</title><category lang=\"en\">Sports</category></programme>"
    ));

    // Refresh where s2 is absent from the new archive so its programs are retained without duplicating category tags.
    fs::write(
        &archive,
        b"<tv><programme channel=\"s1\"><title>Updated Game</title></programme></tv>",
    )
    .unwrap();
    let (lineup, total) = refresh_published_guide(path, &lineup).unwrap().unwrap();
    assert_eq!(total, 2);
    let programs_path = lineup.programs_path(path);
    let refreshed = fs::read_to_string(&programs_path).unwrap();
    assert!(refreshed.contains(
        "<title>Updated Game</title><category lang=\"en\">Sports</category></programme>"
    ));
    assert_eq!(
        refreshed
            .matches(
                "<title>Retained Game</title><category lang=\"en\">Sports</category></programme>"
            )
            .count(),
        1
    );
}

#[test]
fn a_failed_guide_build_leaves_the_previous_publication_current() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path();
    let connection = crate::catalog::init(path).unwrap();
    let revision = Uuid::new_v4();
    connection
        .execute(
            "INSERT INTO state (id, catalog_imported, guide_revision) VALUES (1, 1, ?1)",
            [revision.to_string()],
        )
        .unwrap();
    connection.execute_batch(
        "INSERT INTO source_channels VALUES ('news', 1, 'News feed', 'News', 'news feed', 'news', NULL, 'http://example/credential/news');
         INSERT INTO guide_channels VALUES ('news', 'News', 'news', 'news');",
    ).unwrap();
    fs::create_dir(path.join("guides")).unwrap();
    let archive = path.join("guides").join(format!("{revision}.xmltv"));
    fs::write(&archive, b"<tv><channel id=\"news\"><display-name>News</display-name></channel><programme start=\"20261130120000 +0000\" channel=\"news\"><title>Today</title></programme></tv>").unwrap();
    crate::lineup::unpublished::save(
        path,
        serde_json::from_str(r#"{"groups":[{"id":"g","name":"News","start_number":401,"entries":[{"id":"news","category":"News"}]}]}"#)
            .unwrap(),
    )
    .unwrap();
    let (lineup, report) = publish_saved(path).unwrap();
    assert_eq!(report.programs, 1);
    let lineup_path = path.join("published/lineup.json");
    let programs_path = lineup.programs_path(path);
    assert!(
        !fs::read_to_string(&lineup_path)
            .unwrap()
            .contains("credential")
    );
    assert!(
        fs::read_to_string(&programs_path)
            .unwrap()
            .contains("<title>Today</title>")
    );

    fs::write(&archive, b"<tv><programme channel=\"news\">").unwrap();
    assert!(publish_saved(path).is_err());
    assert!(refresh_published_guide(path, &lineup).is_err());
    assert!(
        fs::read_to_string(&programs_path)
            .unwrap()
            .contains("<title>Today</title>")
    );
}

#[test]
fn refresh_uses_published_guide_ids_and_replaces_only_the_listings() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path();
    let connection = crate::catalog::init(path).unwrap();
    let revision = Uuid::new_v4().to_string();
    connection
        .execute(
            "INSERT INTO state (id, catalog_imported, guide_revision) VALUES (1, 1, ?1)",
            [&revision],
        )
        .unwrap();
    connection.execute_batch(
        "INSERT INTO source_channels VALUES ('news', 1, 'News feed', 'News', 'news feed', 'east', NULL, 'http://example/news');
         INSERT INTO source_channels VALUES ('local', 2, 'Local feed', 'News', 'local feed', 'local', NULL, 'http://example/local');
         INSERT INTO guide_channels VALUES
           ('east', 'News East', 'news east', 'east'), ('west', 'News West', 'news west', 'west'),
           ('local', 'Local News', 'local news', 'local');",
    ).unwrap();
    fs::create_dir(path.join("guides")).unwrap();
    let archive = path.join("guides").join(format!("{revision}.xmltv"));
    fs::write(
        &archive,
        b"<tv><programme channel='east'><title>Yesterday</title></programme><programme channel='local'><title>Local news</title></programme></tv>",
    )
    .unwrap();
    crate::lineup::unpublished::save(
        path,
        serde_json::from_str(
            r#"{"groups":[
                {"id":"g2","name":"Second","start_number":402,"entries":[{"id":"local"}]},
                {"id":"g1","name":"First","start_number":401,"entries":[{"id":"news"}]}
            ]}"#,
        )
        .unwrap(),
    )
    .unwrap();
    let (lineup, _) = publish_saved(path).unwrap();
    assert_eq!(lineup.lineup.channels[0].number, "401");
    assert_eq!(lineup.lineup.channels[1].number, "402");
    let lineup_path = path.join("published/lineup.json");
    let saved_lineup = lineup.lineup.clone();

    // Editing the unpublished draft must not affect guide refresh for the published lineup.
    crate::lineup::unpublished::save(
        path,
        serde_json::from_str(r#"{"groups":[{"id":"g1","name":"First","start_number":499,"entries":[{"id":"news","guide_id":"west"}]}]}"#)
            .unwrap(),
    )
    .unwrap();
    fs::write(&archive, b"<tv><programme channel='east'><title>Today</title></programme><programme channel='west'><title>West feed</title></programme></tv>").unwrap();

    let (lineup, total) = refresh_published_guide(path, &lineup).unwrap().unwrap();
    assert_eq!(total, 2);
    let programs_path = lineup.programs_path(path);
    let updated = fs::read_to_string(&programs_path).unwrap();
    assert!(!updated.contains("<title>Yesterday</title>"));
    assert!(updated.contains("channel=\"401\"><title>Today</title>"));
    assert!(updated.contains("channel=\"402\"><title>Local news</title>"));
    assert!(!updated.contains("West feed"));
    let manifest: Publication = serde_json::from_reader(File::open(lineup_path).unwrap()).unwrap();
    assert_eq!(manifest.lineup, saved_lineup);
    assert_eq!(manifest.programs_path(path), programs_path);

    fs::write(
        archive,
        b"<tv><programme channel='west'><title>West feed</title></programme></tv>",
    )
    .unwrap();
    assert!(refresh_published_guide(path, &lineup).is_err());
    assert_eq!(fs::read_to_string(&programs_path).unwrap(), updated);
}

#[test]
fn pools_share_slots_filter_xmltv_and_route_only_during_scheduled_events() {
    let (data, db, archive) = event_fixture(
        r#"<tv>
        <programme channel="two" start="20990101100000 +0000" stop="20990101110000 +0000"><title>Overflow</title></programme>
        <programme channel="two" start="20990101110000 +0000" stop="20990101120000 +0000"><title>Next</title></programme>
        <programme channel="one" start="20990101050000 -0500" stop="20990101060000 -0500"><title>A &amp; B</title><desc>Final</desc></programme>
        <programme channel="one" start="20990101040000" stop="20990101050000"><title> IDLE </title></programme>
        <programme channel="one" start="20990101050000" stop="20990101060000"><title>Live in 2 hours</title></programme>
        <programme channel="one" start="20000101040000" stop="20000101050000"><title>Old</title></programme>
        <programme channel="one" start="20990101040000"><title>Incomplete</title></programme>
    </tv>"#,
    );
    let path = data.path();
    let selection = || {
        serde_json::from_str(
            r#"{"groups":[{"id":"g","name":"Events","start_number":900,
        "pool":{"slots":1,"deduplicate":false,"filter_mode":"exclude","rules":"^idle$\n^live in \\d+ hours$"},
        "entries":[{"id":"a","category":"Sports"},{"id":"b"},{"id":"c"}]},
        {"id":"next","name":"Regular","start_number":901}]}"#,
        )
        .unwrap()
    };
    let schedules = preview(path, selection(), None).unwrap().schedules;
    assert_eq!(schedules["g"].len(), 3);
    assert_eq!(schedules["g"][0].title, "A & B");
    assert!(schedules["g"][1].number.is_none());
    assert!(unpublished::load(&db).unwrap().is_empty());
    unpublished::save(path, selection()).unwrap();
    assert_eq!(unpublished::current_selection(&db).unwrap(), selection());
    let (published, report) = publish_saved(path).unwrap();
    assert_eq!((report.channels, report.programs), (1, 2));
    let xml = fs::read_to_string(published.programs_path(path)).unwrap();
    assert_eq!(xml.matches("channel=\"900\"").count(), 2);
    assert!(xml.contains("<desc>Final</desc><category lang=\"en\">Sports</category>"));
    assert!(!xml.contains("Overflow"));
    let channel = &published.lineup.channels[0];
    assert_eq!(channel.name, "Events 1");
    let first = &published.schedule["900"][0];
    assert_eq!(
        published
            .current_or_next(channel, first.start - 1)
            .unwrap()
            .source,
        "a"
    );
    assert_eq!(
        published
            .current_or_next(channel, first.start)
            .unwrap()
            .source,
        "a"
    );
    assert_eq!(
        published
            .current_or_next(channel, first.stop)
            .unwrap()
            .source,
        "b"
    );
    assert!(
        published
            .current_or_next(channel, published.schedule["900"][1].stop)
            .is_none()
    );
    assert_eq!(published.source_at(channel, first.start - 1), None);
    assert_eq!(published.source_at(channel, first.start), Some("a"));
    assert_eq!(published.source_at(channel, first.stop), Some("b"));
    assert_eq!(
        published.source_at(channel, published.schedule["900"][1].stop),
        None
    );

    fs::write(&archive,"<tv><programme channel='one' start='20990101050000' stop='20990101060000'><title>Idle</title></programme></tv>").unwrap();
    let (idle, total) = refresh_published_guide(path, &published).unwrap().unwrap();
    assert_eq!(total, 0);
    assert_eq!(idle.lineup, published.lineup);
    assert!(idle.schedule.is_empty());
    assert_eq!(idle.source_at(channel, first.start), None);
    assert!(fs::read(idle.programs_path(path)).unwrap().is_empty());
}

#[test]
fn refresh_preserves_a_game_on_the_second_slot_when_the_first_slot_clears() {
    let pool = Pool {
        id: "sports".into(),
        start_number: 900,
        settings: events::PoolSettings {
            slots: 2,
            filter_mode: events::FilterMode::Exclude,
            deduplicate: false,
            rules: String::new(),
        },
        sources: vec![Source {
            id: "game".into(),
            guide_id: Some("one".into()),
            category: None,
        }],
    };
    let event = Candidate {
        priority: 0,
        payload: (),
        listing: Listing {
            source: "game".into(),
            title: "Game".into(),
            start: 0,
            stop: 3600,
            number: None,
            source_conflict: false,
        },
    };
    let events = events::schedule(&pool, vec![event], &HashMap::from([(("game", 0), 1)]));
    assert_eq!(events[0].listing.number.as_deref(), Some("901"));
}

fn event_fixture(xml: &str) -> (tempfile::TempDir, Connection, std::path::PathBuf) {
    let data = tempfile::tempdir().unwrap();
    let db = catalog::init(data.path()).unwrap();
    let revision = Uuid::new_v4();
    db.execute(
        "INSERT INTO state (id,catalog_imported,guide_revision) VALUES(1,1,?1)",
        [revision.to_string()],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO source_channels VALUES
        ('a',1,'A','Group','a','one',NULL,'http://example/a'),
        ('b',2,'B','Group','b','two',NULL,'http://example/b'),
        ('c',3,'C','Group','c','one',NULL,'http://example/c');
        INSERT INTO guide_channels VALUES ('one','A','a','one'),('two','B','b','two');",
    )
    .unwrap();
    fs::create_dir(data.path().join("guides")).unwrap();
    let archive = data.path().join(format!("guides/{revision}.xmltv"));
    fs::write(&archive, xml).unwrap();
    (data, db, archive)
}

#[test]
fn preview_and_publish_keep_the_refreshed_slot_and_reject_a_changed_guide() {
    use super::super::published::LineupSnapshot;
    use std::sync::Arc;
    let ongoing = "<programme channel='two' start='202001010100' stop='209901010300'><title>B</title></programme>";
    let (data, db, archive) = event_fixture(&format!(
        "<tv><programme channel='one' start='202001010000' stop='209901010200'><title>A</title></programme>{ongoing}</tv>"
    ));
    let path = data.path();
    let selection = |start, name: &str| {
        serde_json::from_value(serde_json::json!({"groups":[
        {"id":"other","name":name,"start_number":10,"entries":[{"id":"c","name":name}]},
        {"id":"g","name":"Pool","start_number":start,"pool":{"slots":2,"deduplicate":false,"filter_mode":"exclude","rules":""},"entries":[{"id":"a"},{"id":"b"}]}
    ]})).unwrap()
    };
    unpublished::save(path, selection(900, "Other")).unwrap();
    let (first, _) = publish_saved(path).unwrap();
    let id = first.lineup.channels[2].id.clone();
    assert_eq!(first.schedule["901"][0].source, "b");
    fs::write(archive, format!("<tv>{ongoing}</tv>")).unwrap();
    let (refreshed, total) = refresh_published_guide(path, &first).unwrap().unwrap();
    // The ordinary channel retains its guide even though 'one' is missing.
    assert_eq!(total, 2);
    assert_eq!(refreshed.schedule["901"][0].source, "b");
    let mut previous = Arc::new(refreshed);
    for start in [900, 950] {
        let reviewed = preview(
            path,
            selection(start, "Renamed"),
            Some(LineupSnapshot(previous.clone())),
        )
        .unwrap();
        let number = (start + 1).to_string();
        assert_eq!(reviewed.schedules["g"][0].number.as_ref(), Some(&number));
        assert_eq!(reviewed.lineup.channels[2].id, id);
        let request = PublishRequest {
            previous: Some(previous.lineup.clone()),
            expected: reviewed.lineup,
            guide_revision: reviewed.guide_revision,
            draft: unpublished::current_selection(&db).unwrap(),
            selection: selection(start, "Renamed"),
        };
        let (next, _) = publish(path, Some(&previous), request).unwrap();
        assert_eq!(next.schedule[&number][0].source, "b");
        previous = Arc::new(next);
    }
    let reviewed = preview(
        path,
        selection(970, "Changed"),
        Some(LineupSnapshot(previous.clone())),
    )
    .unwrap();
    db.execute(
        "UPDATE state SET guide_revision=?1",
        [Uuid::new_v4().to_string()],
    )
    .unwrap();
    let request = PublishRequest {
        previous: Some(previous.lineup.clone()),
        expected: reviewed.lineup,
        guide_revision: reviewed.guide_revision,
        draft: unpublished::current_selection(&db).unwrap(),
        selection: selection(970, "Changed"),
    };
    assert!(
        publish(path, Some(&previous), request)
            .err()
            .unwrap()
            .is::<PublishConflict>()
    );
    assert_eq!(
        unpublished::current_selection(&db).unwrap(),
        selection(950, "Renamed")
    );
}

#[test]
fn shared_guides_deduplicate_per_pool_and_distinguish_source_conflicts() {
    let game = "<programme channel='one' start='209901010100' stop='209901010300'><title>Game</title></programme>";
    let (data,_,_)=event_fixture(&format!("<tv>{game}{game}
        <programme channel='one' start='209901010200' stop='209901010400'><title>Overlap</title></programme>
        <programme channel='one' start='209901010300' stop='209901010500'><title>Next</title></programme></tv>"));
    let selection = || {
        serde_json::from_value(serde_json::json!({"groups":[
        {"id":"g","name":"Pool","start_number":900,"pool":{"slots":2,"deduplicate":false,"filter_mode":"exclude","rules":""},"entries":[{"id":"a"}]},
        {"id":"h","name":"Other","start_number":910,"pool":{"slots":1,"deduplicate":false,"filter_mode":"exclude","rules":""},"entries":[{"id":"c"}]}
    ]})).unwrap()
    };
    let schedules = preview(data.path(), selection(), None).unwrap().schedules;
    for id in ["g", "h"] {
        let schedule = &schedules[id];
        assert_eq!(schedule.len(), 3);
        assert!(schedule[1].source_conflict);
        assert!(schedule[1].number.is_none());
        assert_eq!(schedule[2].number, schedule[0].number);
    }
    unpublished::save(data.path(), selection()).unwrap();
    let (published, report) = publish_saved(data.path()).unwrap();
    assert_eq!(report.programs, 4);
    assert_eq!(published.schedule["900"][0].source, "a");
    assert_eq!(published.schedule["910"][0].source, "c");
}

#[test]
fn title_counts_merge_case_escape_literals_and_limit_suggestions() {
    let mut xml = String::from("<tv>");
    for title in ["Game (HD)+", "GAME (hd)+"]
        .into_iter()
        .map(String::from)
        .chain((0..1000).map(|i| format!("Game {i}")))
    {
        xml.push_str(&format!("<programme channel='one' start='209901010100' stop='209901010200'><title>{title}</title></programme>"));
    }
    xml.push_str("</tv>");
    let (data, _, _) = event_fixture(&xml);
    let report = pool_titles(
        data.path(),
        TitleQuery {
            guide_ids: vec!["one".into(), "one".into()],
            titles: vec![],
            rules: "^game\n\nHD".into(),
        },
    )
    .unwrap();
    assert_eq!(report.suggestions.len(), 12);
    assert_eq!(report.counts, Some(vec![1002, 2]));
    assert_eq!((report.total, report.matched), (1002, 1002));
    let first = &report.suggestions[0];
    assert_eq!(first.count, 2);
    assert_eq!(first.matches, [0, 1]);
    let literal = events::PoolSettings {
        slots: 1,
        filter_mode: events::FilterMode::Exclude,
        deduplicate: false,
        rules: first.pattern.clone(),
    }
    .filter()
    .unwrap();
    assert!(literal.is_match("GAME (HD)+"));
    assert!(!literal.is_match("Game HD"));
}

#[test]
fn empty_first_pool_publishes_idle_slots() {
    let (data, _, _) = event_fixture("<tv/>");
    let selection = || {
        serde_json::from_str(r#"{"groups":[{"id":"empty","name":"Pool","start_number":900,"pool":{"slots":1,"deduplicate":false,"filter_mode":"exclude","rules":""}}]}"#).unwrap()
    };
    let reviewed = preview(data.path(), selection(), None).unwrap();
    let (published, report) = publish(
        data.path(),
        None,
        PublishRequest {
            previous: None,
            expected: reviewed.lineup,
            guide_revision: reviewed.guide_revision,
            draft: unpublished::Selection { groups: vec![] },
            selection: selection(),
        },
    )
    .unwrap();
    assert_eq!(report.channels, 1);
    assert!(published.schedule.is_empty());
}

#[test]
fn same_start_tie_keeps_existing_slot_when_capacity_allows_and_respects_priority_when_full() {
    let make_pool = |slots| Pool {
        id: "sports".into(),
        start_number: 900,
        settings: events::PoolSettings {
            slots,
            filter_mode: events::FilterMode::Exclude,
            deduplicate: false,
            rules: String::new(),
        },
        sources: ["new", "live"]
            .into_iter()
            .map(|id| Source {
                id: id.into(),
                guide_id: None,
                category: None,
            })
            .collect(),
    };
    let make_candidates = || {
        vec![
            Candidate {
                priority: 0,
                payload: (),
                listing: Listing {
                    source: "new".into(),
                    title: "New".into(),
                    start: 100,
                    stop: 200,
                    number: None,
                    source_conflict: false,
                },
            },
            Candidate {
                priority: 1,
                payload: (),
                listing: Listing {
                    source: "live".into(),
                    title: "Live".into(),
                    start: 100,
                    stop: 200,
                    number: None,
                    source_conflict: false,
                },
            },
        ]
    };
    let previous = HashMap::from([(("live", 100), 0)]);

    let two_slots = events::schedule(&make_pool(2), make_candidates(), &previous);
    assert_eq!(two_slots[0].listing.number.as_deref(), Some("901"));
    assert_eq!(two_slots[1].listing.number.as_deref(), Some("900"));

    let one_slot = events::schedule(&make_pool(1), make_candidates(), &previous);
    assert_eq!(one_slot[0].listing.number.as_deref(), Some("900"));
    assert_eq!(one_slot[1].listing.number, None);
}

#[test]
fn timestamp_accepts_compact_utc_and_colon_offsets() {
    assert_eq!(
        timestamp("20990101100000+0000"),
        timestamp("20990101100000 +0000")
    );
    assert_eq!(
        timestamp("20990101100000Z"),
        timestamp("20990101100000 +0000")
    );
    assert_eq!(
        timestamp("20990101100000 UTC"),
        timestamp("20990101100000 +0000")
    );
    assert_eq!(
        timestamp("20990101100000 -05:00"),
        timestamp("20990101100000 -0500")
    );
    assert_eq!(timestamp("20990101100000 bogus"), None);
}

#[test]
fn inclusion_rules_apply_to_preview_saved_publication_and_refresh() {
    let (data, db, _) = event_fixture(
        r#"<tv>
        <programme channel="one" start="209901010100" stop="209901010200"><title>News</title></programme>
        <programme channel="one" start="209901010200" stop="209901010300"><title>NFL Football</title></programme>
        <programme channel="one" start="209901010300" stop="209901010400"><title>Hockey</title></programme>
    </tv>"#,
    );
    let path = data.path();
    let selection = |mode, rules| {
        serde_json::from_value(serde_json::json!({"groups":[
        {"id":"g","name":"Pool","start_number":900,"pool":{"slots":1,"deduplicate":false,"filter_mode":mode,"rules":rules},"entries":[{"id":"a"}]}
    ]})).unwrap()
    };
    for mode in ["include", "exclude"] {
        assert_eq!(
            preview(path, selection(mode, "  \n "), None)
                .unwrap()
                .schedules["g"]
                .len(),
            3
        );
    }
    let draft = || selection("include", "^nfl\n\nHockey$");
    let preview = preview(path, draft(), None).unwrap();
    assert_eq!(
        preview.schedules["g"]
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        ["NFL Football", "Hockey"]
    );
    unpublished::save(path, draft()).unwrap();
    assert_eq!(unpublished::current_selection(&db).unwrap(), draft());
    let (published, report) = publish_saved(path).unwrap();
    assert_eq!(report.programs, 2);
    let (refreshed, total) = refresh_published_guide(path, &published).unwrap().unwrap();
    assert_eq!(total, 2);
    assert!(
        !fs::read_to_string(refreshed.programs_path(path))
            .unwrap()
            .contains("News")
    );
}

#[test]
fn merging_duplicate_events_uses_source_order_before_slot_assignment_and_on_refresh() {
    let (data, db, archive) = event_fixture(
        r#"<tv>
        <programme channel="one" start="209901011300 -0500" stop="209901011600 -0500"><title>Game</title><desc>First in XML</desc></programme>
        <programme channel="two" start="209901011800" stop="209901012100"><title>Game</title><desc>Preferred feed</desc></programme>
    </tv>"#,
    );
    let path = data.path();
    let selection = |deduplicate| {
        serde_json::from_value(serde_json::json!({"groups":[
        {"id":"g","name":"Pool","start_number":900,"pool":{"slots":1,"filter_mode":"include","rules":"^Game","deduplicate":deduplicate},"entries":[{"id":"b"},{"id":"a"}]}
    ]})).unwrap()
    };
    let separate = preview(path, selection(false), None).unwrap();
    assert_eq!(separate.schedules["g"].len(), 2);
    assert!(separate.schedules["g"][1].number.is_none());

    let merged = preview(path, selection(true), None).unwrap();
    assert_eq!(merged.schedules["g"].len(), 1);
    assert_eq!(merged.schedules["g"][0].source, "b");
    unpublished::save(path, selection(true)).unwrap();
    assert_eq!(
        unpublished::current_selection(&db).unwrap(),
        selection(true)
    );
    let (published, report) = publish_saved(path).unwrap();
    assert_eq!(report.programs, 1);
    assert_eq!(published.schedule["900"][0].source, "b");
    let guide = fs::read_to_string(published.programs_path(path)).unwrap();
    assert!(guide.contains("Preferred feed"));
    assert!(!guide.contains("First in XML"));

    fs::write(archive, r#"<tv>
        <programme channel="one" start="209901021800" stop="209901022100"><title>Game 2</title></programme>
        <programme channel="two" start="209901021800" stop="209901022100"><title>Game 2</title></programme>
    </tv>"#).unwrap();
    let (refreshed, total) = refresh_published_guide(path, &published).unwrap().unwrap();
    assert_eq!(total, 1);
    assert_eq!(refreshed.schedule["900"][0].source, "b");
    assert!(
        fs::read_to_string(refreshed.programs_path(path))
            .unwrap()
            .contains("Game 2")
    );
}

#[test]
fn merging_requires_the_same_title_start_and_stop() {
    let (data, _, _) = event_fixture(
        r#"<tv>
        <programme channel="one" start="209901011800" stop="209901012100"><title>Game</title></programme>
        <programme channel="two" start="209901011800" stop="209901012100"><title>Other game</title></programme>
        <programme channel="two" start="209901011800" stop="209901012101"><title>Game</title></programme>
        <programme channel="two" start="209901011801" stop="209901012100"><title>Game</title></programme>
    </tv>"#,
    );
    let selection = serde_json::from_value(serde_json::json!({"groups":[
        {"id":"g","name":"Pool","start_number":900,"pool":{"slots":2,"filter_mode":"exclude","rules":"","deduplicate":true},"entries":[{"id":"a"},{"id":"b"}]}
    ]})).unwrap();
    let result = preview(data.path(), selection, None).unwrap();
    assert_eq!(result.schedules["g"].len(), 4);
}

#[test]
fn merged_event_uses_the_first_free_source_and_reports_one_conflict_when_all_are_busy() {
    let (data, _, _) = event_fixture(
        r#"<tv>
        <programme channel="one" start="209901011200" stop="209901011400"><title>Hockey</title></programme>
        <programme channel="one" start="209901011300" stop="209901011500"><title>Football</title></programme>
        <programme channel="two" start="209901011300" stop="209901011500"><title>Football</title></programme>
        <programme channel="one" start="209901011330" stop="209901011600"><title>Tennis</title></programme>
        <programme channel="two" start="209901011330" stop="209901011600"><title>Tennis</title></programme>
    </tv>"#,
    );
    let selection = serde_json::from_value(serde_json::json!({"groups":[
        {"id":"g","name":"Pool","start_number":900,"pool":{"slots":3,"filter_mode":"exclude","rules":"","deduplicate":true},"entries":[{"id":"a"},{"id":"b"}]}
    ]})).unwrap();
    let result = preview(data.path(), selection, None).unwrap();
    let rows = &result.schedules["g"];
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].title, "Football");
    assert_eq!(rows[1].source, "b");
    assert_eq!(rows[1].number.as_deref(), Some("901"));
    assert_eq!(rows[2].title, "Tennis");
    assert!(rows[2].source_conflict);
    assert!(rows[2].number.is_none());
}

#[test]
fn counts_apply_case_sensitive_rules_before_grouping_suggestions() {
    let (data, _, _) = event_fixture(
        r#"<tv>
        <programme channel="one" start="209901011200" stop="209901011400"><title>Game</title></programme>
        <programme channel="one" start="209901011400" stop="209901011500"><title>GAME</title></programme>
    </tv>"#,
    );
    let report = pool_titles(
        data.path(),
        TitleQuery {
            guide_ids: vec!["one".into()],
            titles: vec![],
            rules: "(?-i)^Game$".into(),
        },
    )
    .unwrap();
    assert_eq!((report.total, report.matched), (2, 1));
    assert_eq!(report.counts, Some(vec![1]));
    assert_eq!(report.suggestions.len(), 1);
    assert_eq!(report.suggestions[0].count, 2);
}

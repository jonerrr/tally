use super::*;

fn publish_saved(data_dir: &Path) -> crate::Result<(Publication, PublishReport)> {
    let db = catalog::open_read_only(data_dir)?;
    let lineup = publication_lineup(unpublished::load(&db)?)?;
    persist_publication(data_dir, lineup, open_source_guide(&db, data_dir)?)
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
                event_slot: false,
            },
            ProgramTarget {
                number: "402",
                category: Some("News"),
                event_slot: false,
            },
        ],
    )]
    .into();
    let mut output = Vec::new();
    let result = copy_programs(
        &input[..],
        &mut output,
        &selected,
        Timestamp::now().as_second(),
    )
    .unwrap();
    assert_eq!(result.covered, HashSet::from(["201", "402"]));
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
        "INSERT INTO source_channels VALUES ('g1', 1, 'Game 1', 'Sports', 'game 1', 'sports', 's1', NULL, 'http://example/1');
         INSERT INTO source_channels VALUES ('g2', 2, 'Game 2', 'Sports', 'game 2', 'sports', 's2', NULL, 'http://example/2');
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
            r#"{"channels":[{"id":"g1","number":"201", "event_slot":false,"category":"Sports"},{"id":"g2","number":"202", "event_slot":false,"category":"Sports"}]}"#,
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
    assert_eq!(refresh_published_guide(path, &lineup).unwrap(), Some(2));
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
        "INSERT INTO source_channels VALUES ('news', 1, 'News feed', 'News', 'news feed', 'news', 'news', NULL, 'http://example/credential/news');
         INSERT INTO guide_channels VALUES ('news', 'News', 'news', 'news');",
    ).unwrap();
    fs::create_dir(path.join("guides")).unwrap();
    let archive = path.join("guides").join(format!("{revision}.xmltv"));
    fs::write(&archive, b"<tv><channel id=\"news\"><display-name>News</display-name></channel><programme start=\"20261130120000 +0000\" channel=\"news\"><title>Today</title></programme></tv>").unwrap();
    crate::lineup::unpublished::save(
        path,
        serde_json::from_str(
            r#"{"channels":[{"id":"news","number":"401", "event_slot":false,"category":"News"}]}"#,
        )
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
        "INSERT INTO source_channels VALUES ('news', 1, 'News feed', 'News', 'news feed', 'news', 'east', NULL, 'http://example/news');
         INSERT INTO source_channels VALUES ('local', 2, 'Local feed', 'News', 'local feed', 'news', 'local', NULL, 'http://example/local');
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
            r#"{"channels":[{"id":"news","number":"401", "event_slot":false},{"id":"local","number":"402", "event_slot":false}]}"#,
        )
        .unwrap(),
    )
    .unwrap();
    let (lineup, _) = publish_saved(path).unwrap();
    let lineup_path = path.join("published/lineup.json");
    let programs_path = lineup.programs_path(path);
    let saved_manifest = fs::read_to_string(&lineup_path).unwrap();

    // Editing the unpublished draft must not affect guide refresh for the published lineup.
    crate::lineup::unpublished::save(
        path,
        serde_json::from_str(
            r#"{"channels":[{"id":"news","number":"499", "event_slot":false,"guide_id":"west"}]}"#,
        )
        .unwrap(),
    )
    .unwrap();
    fs::write(&archive, b"<tv><programme channel='east'><title>Today</title></programme><programme channel='west'><title>West feed</title></programme></tv>").unwrap();

    assert_eq!(refresh_published_guide(path, &lineup).unwrap(), Some(2));
    let updated = fs::read_to_string(&programs_path).unwrap();
    assert!(!updated.contains("<title>Yesterday</title>"));
    assert!(updated.contains("channel=\"401\"><title>Today</title>"));
    assert!(updated.contains("channel=\"402\"><title>Local news</title>"));
    assert!(!updated.contains("West feed"));
    assert_eq!(fs::read_to_string(&lineup_path).unwrap(), saved_manifest);

    fs::write(
        archive,
        b"<tv><programme channel='west'><title>West feed</title></programme></tv>",
    )
    .unwrap();
    assert!(refresh_published_guide(path, &lineup).is_err());
    assert_eq!(fs::read_to_string(&programs_path).unwrap(), updated);
}

#[test]
fn healthy_guide_can_clear_an_idle_event_lineup_without_changing_channel_identity() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path();
    let db = catalog::init(path).unwrap();
    let revision = Uuid::new_v4();
    db.execute(
        "INSERT INTO state (id, catalog_imported, guide_revision) VALUES (1, 1, ?1)",
        [revision.to_string()],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO source_channels VALUES ('slot', 1, 'Slot 01: Provider Announcement', 'Sports', 'slot 01: provider announcement', 'sports', 'slot', NULL, 'http://example/1');
         INSERT INTO guide_channels VALUES ('slot', 'Slot', 'slot', 'slot');"
    ).unwrap();
    unpublished::save(
        path,
        serde_json::from_str(
            r#"{"channels":[{"id":"slot","number":"301","name":"Slot 01","event_slot":true}]}"#,
        )
        .unwrap(),
    )
    .unwrap();
    fs::create_dir(path.join("guides")).unwrap();
    let archive = path.join("guides").join(format!("{revision}.xmltv"));
    fs::write(&archive, r#"<tv><channel id="slot"/>
      <programme channel="slot" start="20000101000000 +0000" stop="20000101010000 +0000"><title>Expired</title></programme>
      <programme channel="slot" start="20990101000000 +0000" stop="20990101010000 +0000"><title>live in 1 hour</title></programme>
      <programme channel="slot" start="20990101010000 +0000" stop="20990101020000 +0000"><title>Actual game</title><desc>Original description</desc></programme>
      </tv>"#).unwrap();
    let (publication, report) = publish_saved(path).unwrap();
    assert_eq!(report.channels_with_programs, 1);
    assert_eq!(report.programs, 1);
    let programs = publication.programs_path(path);
    let original = fs::read_to_string(&programs).unwrap();
    assert!(original.contains("<title>Actual game</title><desc>Original description</desc>"));
    assert!(!original.contains("Provider Announcement"));
    let manifest = path.join("published/lineup.json");
    let before = fs::read(&manifest).unwrap();

    fs::write(&archive, r#"<tv><channel id="slot"/></tv>"#).unwrap();
    assert!(refresh_published_guide(path, &publication).is_err());
    assert_eq!(fs::read_to_string(&programs).unwrap(), original);

    fs::write(
        &archive,
        r#"<tv><channel id="slot"/><channel id="other"/>
        <programme channel="other"><title>Other programme</title></programme></tv>"#,
    )
    .unwrap();
    assert_eq!(
        refresh_published_guide(path, &publication).unwrap(),
        Some(0)
    );
    assert!(fs::read(&programs).unwrap().is_empty());
    assert_eq!(fs::read(manifest).unwrap(), before);
    let header = guide_header(&publication.lineup.channels, None).unwrap();
    assert!(
        String::from_utf8(header)
            .unwrap()
            .contains(r#"<channel id="301"><display-name>Slot 01</display-name>"#)
    );
}

use super::*;
use serde_json::json;

#[test]
fn unpublished_lineup_preserves_numbers_and_overrides_and_reports_unavailable_streams() {
    let directory = tempfile::tempdir().unwrap();
    let connection = crate::catalog::init(directory.path()).unwrap();
    connection.execute_batch(
        "INSERT INTO state (id, catalog_imported) VALUES (1, 1);
         INSERT INTO source_channels VALUES ('news', 1, 'News feed', 'Broadcast', 'news feed', 'broadcast', 'news.default', NULL, 'http://fake/credential/news');
         INSERT INTO source_channels VALUES ('event', 2, 'Current event', 'Sports', 'current event', 'sports', '', NULL, 'http://fake/credential/event');
         INSERT INTO guide_channels VALUES
           ('news.override', 'Local News', 'local news', 'news.override'),
           ('news.default', 'Original News', 'original news', 'news.default');",
    ).unwrap();
    let selection = json!({ "channels": [
        {"id":"news","number":"101", "event_slot":false,"name":"News","guide_id":"news.override","category":"News"},
        {"id":"event","number":"104.1", "event_slot":false},
    ]});
    let saved = save(directory.path(), serde_json::from_value(selection).unwrap()).unwrap();
    assert_eq!(saved.len(), 2);
    assert!(saved[0].guide_status == GuideStatus::Matched);
    assert!(saved.iter().all(|channel| channel.available));

    let invalid = json!({ "channels": [
        {"id":"news","number":"101", "event_slot":false},
        {"id":"missing","number":"104", "event_slot":false},
    ]});
    let err = save(directory.path(), serde_json::from_value(invalid).unwrap()).unwrap_err();
    assert!(err.is::<UserError>());

    let draft = show(directory.path()).unwrap();
    assert_eq!(draft[0].name, "News");
    assert_eq!(draft[0].guide_name.as_deref(), Some("Local News"));
    assert_eq!(draft[0].category.as_deref(), Some("News"));
    assert!(draft[1].category.is_none());
    assert!(
        !serde_json::to_string(&draft)
            .unwrap()
            .contains("credential")
    );

    connection
        .execute(
            "UPDATE source_channels SET name = ?1 WHERE id = 'event'",
            ["Next event"],
        )
        .unwrap();
    assert_eq!(show(directory.path()).unwrap()[1].name, "Next event");
    connection
        .execute("DELETE FROM source_channels WHERE id = 'event'", [])
        .unwrap();
    let draft = show(directory.path()).unwrap();
    assert_eq!(draft[1].number, "104.1");
    assert!(!draft[1].available);
}

#[test]
fn rejects_duplicate_numbers_even_when_they_use_different_padding() {
    let selection: Selection = serde_json::from_value(json!({ "channels": [
        {"id":"first","number":"9.1", "event_slot":false}, {"id":"second","number":"009.01", "event_slot":false},
    ]}))
    .unwrap();
    let err = validate(&selection).unwrap_err();
    assert!(err.is::<UserError>());
}

#[test]
fn rejects_unsupported_plex_categories() {
    let selection: Selection = serde_json::from_value(json!({ "channels": [
        {"id":"first","number":"10", "event_slot":false,"category":"Documentary"},
    ]}))
    .unwrap();
    let err = validate(&selection).unwrap_err();
    assert!(err.is::<UserError>());
}

#[test]
fn rejects_event_slot_without_display_name() {
    let missing: Selection = serde_json::from_value(json!({ "channels": [
        {"id":"first","number":"10","event_slot":true},
    ]}))
    .unwrap();
    let err = validate(&missing).unwrap_err();
    assert!(err.is::<UserError>());
}

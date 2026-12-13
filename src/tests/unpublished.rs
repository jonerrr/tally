use super::*;
use serde_json::json;

#[test]
fn unpublished_lineup_assigns_group_numbers_keeps_overrides_and_reports_unavailable_streams() {
    let directory = tempfile::tempdir().unwrap();
    let connection = crate::catalog::init(directory.path()).unwrap();
    connection.execute_batch(
        "INSERT INTO state (id, catalog_imported) VALUES (1, 1);
         INSERT INTO source_channels VALUES ('news', 1, 'News feed', 'Broadcast', 'news feed', 'news.default', NULL, 'http://fake/credential/news');
         INSERT INTO source_channels VALUES ('event', 2, 'Current event', 'Sports', 'current event', '', NULL, 'http://fake/credential/event');
         INSERT INTO source_channels VALUES ('extra', 3, 'Extra feed', 'Broadcast', 'extra feed', '', NULL, 'http://fake/credential/extra');
         INSERT INTO guide_channels VALUES
           ('news.override', 'Local News', 'local news', 'news.override'),
           ('news.default', 'Original News', 'original news', 'news.default');",
    ).unwrap();
    let selection = json!({
        "groups": [
            {
                "id": "g-news",
                "name": "News",
                "start_number": 100,
                "entries": [
                    {
                        "id": "news",
                        "name": "News",
                        "guide_id": "news.override",
                        "category": "News"
                    },
                    {
                        "id": "event"
                    }
                ]
            },
            {
                "id": "g-empty",
                "name": "Empty",
                "start_number": 200,
                "entries": []
            }
        ]
    });
    let saved = save(directory.path(), serde_json::from_value(selection).unwrap()).unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].entries.len(), 2);
    assert_eq!(saved[0].entries[0].number, "100");
    assert_eq!(saved[0].entries[1].number, "101");
    assert!(saved[0].entries[0].guide_status == GuideStatus::Matched);
    assert!(saved[0].entries.iter().all(|entry| entry.available));
    assert_eq!(saved[1].name, "Empty");
    assert!(saved[1].entries.is_empty());

    let invalid = json!({
        "groups": [{
            "id": "g1",
            "name": "News",
            "start_number": 100,
            "entries": [
                {"id": "news"},
                {"id": "missing"}
            ]
        }]
    });
    let err = save(directory.path(), serde_json::from_value(invalid).unwrap()).unwrap_err();
    assert!(err.is::<UserError>());

    let draft = show(directory.path()).unwrap();
    assert_eq!(draft[0].entries[0].name, "News");
    assert_eq!(
        draft[0].entries[0].guide_name.as_deref(),
        Some("Local News")
    );
    assert_eq!(draft[0].entries[0].category.as_deref(), Some("News"));
    assert!(draft[0].entries[1].category.is_none());
    assert!(
        !serde_json::to_string(&draft)
            .unwrap()
            .contains("credential")
    );

    connection
        .execute(
            "UPDATE source_channels SET name = ?1 WHERE id = 'event'",
            ["NBA 01: Nuggets vs. 76ers @ 2 Dec 06:58 PM ET"],
        )
        .unwrap();
    assert_eq!(
        show(directory.path()).unwrap()[0].entries[1].name,
        "NBA 01: Nuggets vs. 76ers @ 2 Dec 06:58 PM ET"
    );
    connection
        .execute("DELETE FROM source_channels WHERE id = 'event'", [])
        .unwrap();
    let draft = show(directory.path()).unwrap();
    assert_eq!(draft[0].entries[1].number, "101");
    assert!(!draft[0].entries[1].available);
}

#[test]
fn rejects_overlapping_and_invalid_group_ranges() {
    let duplicate_start: Selection = serde_json::from_value(json!({
        "groups": [
            {"id": "g1", "name": "One", "start_number": 100, "entries": []},
            {"id": "g2", "name": "Two", "start_number": 100, "entries": []}
        ]
    }))
    .unwrap();
    assert!(validate(&duplicate_start).unwrap_err().is::<UserError>());

    let overlapping: Selection = serde_json::from_value(json!({
        "groups": [
            {
                "id": "g1",
                "name": "One",
                "start_number": 100,
                "entries": [
                    {"id": "a"},
                    {"id": "b"},
                    {"id": "c"}
                ]
            },
            {
                "id": "g2",
                "name": "Two",
                "start_number": 102,
                "entries": []
            }
        ]
    }))
    .unwrap();
    assert!(validate(&overlapping).unwrap_err().is::<UserError>());

    let zero_start: Selection = serde_json::from_value(json!({
        "groups": [{"id": "g1", "name": "One", "start_number": 0, "entries": []}]
    }))
    .unwrap();
    assert!(validate(&zero_start).unwrap_err().is::<UserError>());

    let blank_name: Selection = serde_json::from_value(json!({
        "groups": [{"id": "g1", "name": "   ", "start_number": 100, "entries": []}]
    }))
    .unwrap();
    assert!(validate(&blank_name).unwrap_err().is::<UserError>());
}

#[test]
fn rejects_duplicate_entry_ids_and_unsupported_categories() {
    let dup_entry: Selection = serde_json::from_value(json!({
        "groups": [
            {
                "id": "g1",
                "name": "One",
                "start_number": 100,
                "entries": [{"id": "same"}]
            },
            {
                "id": "g2",
                "name": "Two",
                "start_number": 200,
                "entries": [{"id": "same"}]
            }
        ]
    }))
    .unwrap();
    assert!(validate(&dup_entry).unwrap_err().is::<UserError>());

    let bad_category: Selection = serde_json::from_value(json!({
        "groups": [{
            "id": "g1",
            "name": "One",
            "start_number": 100,
            "entries": [{
                "id": "a",
                "category": "Documentary"
            }]
        }]
    }))
    .unwrap();
    assert!(validate(&bad_category).unwrap_err().is::<UserError>());
}

#[test]
fn save_sorts_groups_by_start_number_and_trims_names() {
    let directory = tempfile::tempdir().unwrap();
    let connection = crate::catalog::init(directory.path()).unwrap();
    connection
        .execute_batch(
            "INSERT INTO state (id, catalog_imported) VALUES (1, 1);
             INSERT INTO source_channels VALUES ('one', 1, 'One', 'News', 'one', '', NULL, 'http://fake/one');
             INSERT INTO source_channels VALUES ('two', 2, 'Two', 'Sports', 'two', '', NULL, 'http://fake/two');",
        )
        .unwrap();

    let selection: Selection = serde_json::from_value(json!({
        "groups": [
            {
                "id": "g2",
                "name": "  Sports  ",
                "start_number": 200,
                "entries": [{"id": "two", "name": "  Sports Two  "}]
            },
            {
                "id": "g1",
                "name": "  News  ",
                "start_number": 100,
                "entries": [{"id": "one"}]
            }
        ]
    }))
    .unwrap();

    let loaded = save(directory.path(), selection).unwrap();
    assert_eq!(loaded[0].id, "g1");
    assert_eq!(loaded[0].name, "News");
    assert_eq!(loaded[1].id, "g2");
    assert_eq!(loaded[1].name, "Sports");
    assert_eq!(loaded[1].entries[0].name, "Sports Two");

    let draft = current_selection(&connection).unwrap();
    assert_eq!(draft.groups[0].id, "g1");
    assert_eq!(draft.groups[0].name, "News");
    assert_eq!(draft.groups[1].id, "g2");
    assert_eq!(draft.groups[1].name, "Sports");
    assert_eq!(
        draft.groups[1].entries[0].name.as_deref(),
        Some("Sports Two")
    );
}

#[test]
fn event_pool_validates_filters_and_reserves_its_virtual_channel_range() {
    let group = |slots, rules| {
        serde_json::from_value(json!({"groups":[
        {"id":"a","name":"Pool","start_number":100,"pool":{"slots":slots,"deduplicate":false,"filter_mode":"exclude","rules":rules}},
        {"id":"b","name":"News","start_number":102}
    ]})).unwrap()
    };
    assert!(validate(&group(2, "")).is_ok());
    assert!(validate(&group(3, "")).is_err());
    assert!(validate(&group(0, "")).is_err());
    let message = validate(&group(1, "valid\n\n[")).unwrap_err().to_string();
    assert!(message.contains("Pool") && message.contains("line 3"));

    let max_start: Selection = serde_json::from_value(json!({"groups":[
        {"id":"a","name":"Pool","start_number":u32::MAX,"pool":{"slots":1,"deduplicate":false,"filter_mode":"exclude","rules":""},"entries":[
            {"id":"one","name":null},
            {"id":"two","name":"   "}
        ]}
    ]}))
    .unwrap();
    let blank_message = validate(&max_start).unwrap_err().to_string();
    assert!(blank_message.contains("#2"));
}

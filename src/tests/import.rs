use super::*;
use std::io::Write;

#[test]
fn bad_guides_preserve_the_last_guide_without_blocking_catalog_updates() {
    let data = tempfile::tempdir().unwrap();
    catalog::init(data.path()).unwrap();
    let guides = data.path().join("guides");
    fs::create_dir(&guides).unwrap();
    let guide = br#"<?xml version="1.0"?><!DOCTYPE tv SYSTEM "xmltv.dtd"><tv>
<channel id="news"><display-name><![CDATA[News]]> &amp; Weather</display-name></channel>
<channel id="sports"><display-name>Sports</display-name></channel>
<programme channel="news" start="20261130000000 +0000"><title>News</title></programme>
</tv>"#;
    let first = br#"[
            {"stream_id":11,"category_id":"1","name":"News, East","stream_icon":"/logo.png","epg_channel_id":"news"},
            {"stream_id":"22","category_id":2,"name":"Sports East","epg_channel_id":"sports"},
            {"stream_id":33,"category_id":"2","name":"Sports West","epg_channel_id":"sports"},
            {"stream_id":33,"category_id":"2","name":"Sports West Duplicate"}
        ]"#;
    let revised = br#"[
            {"stream_id":"33","category_id":"2","name":"Sports West Renamed","epg_channel_id":"sports"},
            {"stream_id":"11","category_id":"1","name":"News Updated","epg_channel_id":"news"},
            {"stream_id":22,"category_id":"2","name":"Sports East","epg_channel_id":"sports"}
        ]"#;
    ingest_catalog(data.path(), live_catalog(first, "fake-old-credential")).unwrap();
    assert!(catalog::catalog_ready(&catalog::open_read_only(data.path()).unwrap()).unwrap());
    ingest_guide(data.path(), &guides, gzip(&guides, guide)).unwrap();
    let before = list(data.path());
    assert_eq!(before.len(), 3);
    assert_eq!(before[0]["id"], "11");
    assert_eq!(before[0]["group"], "World, News");
    assert_eq!(before[0]["guide_name"], "News & Weather");

    for bad in [
        b"<tv><channel id='news'>".as_slice(),
        b"<tv><channel id='news'/></tv>",
        b"<tv><channel id='news'/><programme channel='news'>",
    ] {
        assert!(ingest_guide(data.path(), &guides, download_bytes(&guides, bad)).is_err());
    }
    ingest_catalog(data.path(), live_catalog(revised, "fake-new-credential")).unwrap();
    let updated = list(data.path());
    assert_eq!(before[0]["id"], updated[1]["id"]);
    assert_eq!(before[1]["id"], updated[2]["id"]);
    assert_eq!(updated[1]["guide_name"], "News & Weather");
    assert_eq!(fs::read_dir(&guides).unwrap().count(), 1);
}

#[test]
fn guide_search_and_auto_matching_normalize_imported_names() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path();
    catalog::init(path).unwrap();
    let guides = path.join("guides");
    fs::create_dir(&guides).unwrap();
    let guide = "<tv><channel id='ÉMISSION.FR'><display-name>Émission    locale</display-name></channel></tv>";
    ingest_guide(path, &guides, download_bytes(&guides, guide.as_bytes())).unwrap();
    assert_localized_guide_search(path);

    let streams = r#"[{"stream_id":11,"name":"Émission    locale"}]"#;
    ingest_catalog(path, live_catalog(streams.as_bytes(), "fake-credential")).unwrap();
    let catalog = catalog::search(path, "", None, 0, 10).unwrap();
    let response = serde_json::to_value(catalog).unwrap();
    assert_eq!(response["channels"][0]["guide_id"], "ÉMISSION.FR");
}

fn assert_localized_guide_search(path: &Path) {
    for query in ["ÉMISSION.FR", "émission locale"] {
        let entries = catalog::search_guide(path, query).unwrap();
        let results = serde_json::to_value(entries).unwrap();
        assert_eq!(results[0]["id"], "ÉMISSION.FR");
    }
}

#[test]
fn imports_latin1_channel_ids_and_names_after_a_long_xml_declaration() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path();
    catalog::init(path).unwrap();
    let guides = path.join("guides");
    fs::create_dir(&guides).unwrap();
    let guide = b"<?xml version='1.0'                                           encoding='ISO-8859-1'?>\
        <tv><channel id='\xc9MISSION.FR'><display-name>\xc9mission locale</display-name></channel></tv>";
    ingest_guide(path, &guides, gzip(&guides, guide)).unwrap();
    assert_localized_guide_search(path);
}

#[test]
fn catalog_suggests_categories_only_for_clear_group_or_name_matches() {
    let data = tempfile::tempdir().unwrap();
    let db = catalog::init(data.path()).unwrap();
    db.execute_batch(
        "INSERT INTO source_channels VALUES
        ('1', 1, 'Game Pass 01', 'NFL Game Pass 🏈', 'game pass 01', 'nfl game pass 🏈', '', NULL, 'https://example/1'),
        ('2', 2, 'BBC News HD', 'UK', 'bbc news hd', 'uk', '', NULL, 'https://example/2'),
        ('3', 3, 'Independent', 'Sports & Movies', 'independent', 'sports & movies', '', NULL, 'https://example/3'),
        ('4', 4, 'Independent', 'UK', 'independent', 'uk', '', NULL, 'https://example/4');"
    ).unwrap();
    let rows =
        serde_json::to_value(catalog::search(data.path(), "", None, 0, 10).unwrap()).unwrap();
    assert_eq!(rows["channels"][0]["suggested_category"], "Sports");
    assert_eq!(rows["channels"][1]["suggested_category"], "News");
    assert!(rows["channels"][2]["suggested_category"].is_null());
    assert!(rows["channels"][3]["suggested_category"].is_null());
}

#[test]
fn rejects_incompatible_database_schema_version() {
    let data = tempfile::tempdir().unwrap();
    let legacy = rusqlite::Connection::open(data.path().join("catalog.sqlite3")).unwrap();
    legacy
        .execute_batch("CREATE TABLE state (id INTEGER PRIMARY KEY); PRAGMA user_version = 1;")
        .unwrap();
    drop(legacy);
    assert!(catalog::init(data.path()).is_err());
}

fn list(data: &Path) -> Vec<serde_json::Value> {
    let db = catalog::open_read_only(data).unwrap();
    let query = "SELECT channel.id, channel.group_name, guide.name
                 FROM source_channels AS channel
                 LEFT JOIN guide_channels AS guide ON channel.tvg_id = guide.guide_id
                 ORDER BY channel.position";
    db.prepare(query)
        .unwrap()
        .query_map([], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, String>(0)?,
                "group": row.get::<_, String>(1)?,
                "guide_name": row.get::<_, Option<String>>(2)?,
            }))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn live_catalog(body: &[u8], password: &str) -> LiveCatalog {
    LiveCatalog {
        streams: body.to_vec(),
        categories: [
            ("1".into(), "World, News".into()),
            ("2".into(), "Sports".into()),
        ]
        .into(),
        account: Account::new(
            "https://provider.example/iptv/",
            "fake-user".into(),
            password.into(),
        )
        .unwrap(),
        output: Output::Ts,
    }
}

fn gzip(directory: &Path, body: &[u8]) -> NamedTempFile {
    let mut writer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    writer.write_all(body).unwrap();
    download_bytes(directory, &writer.finish().unwrap())
}

fn download_bytes(directory: &Path, body: &[u8]) -> NamedTempFile {
    let mut file = NamedTempFile::new_in(directory).unwrap();
    file.write_all(body).unwrap();
    file
}

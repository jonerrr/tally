use super::*;

fn playlist(body: &str) -> crate::Result<Vec<Channel>> {
    parse(
        body.as_bytes(),
        &Url::parse("https://provider.test/tv/get.php?password=secret")?,
    )
}

#[test]
fn imports_extended_metadata_and_keeps_variants_with_the_same_guide_id() {
    let channels = playlist("\u{feff}#EXTM3U url-tvg=\"guide.xml\"\r\n\
        #EXTINF:-1 tvg-id=\"news\" tvg-name=\"Fallback\" tvg-logo=\"logos/1.png\" group-title=\"US, News\",News, East\r\n\
        # a comment\r\n\
        live/one.m3u8?token=secret\r\n\
        #EXTINF:-1 tvg-id=news tvg-name='News HD',\n\
        #EXTGRP:Sports\nhttps://cdn.test/hd.ts\n").unwrap();
    assert_eq!(channels.len(), 2);
    assert_eq!(channels[0].name, "News, East");
    assert_eq!(channels[0].group, "US, News");
    assert_eq!(
        channels[0].logo.as_deref(),
        Some("https://provider.test/tv/logos/1.png")
    );
    assert_eq!(
        channels[0].stream_url,
        "https://provider.test/tv/live/one.m3u8?token=secret"
    );
    assert_eq!(channels[1].name, "News HD");
    assert_eq!(channels[1].group, "Sports");
    assert_eq!(channels[0].epg_id, channels[1].epg_id);
    assert_ne!(channels[0].id, channels[1].id);

    let revised = playlist("#EXTM3U\n#EXTINF:-1,Renamed\nhttps://cdn.test/hd.ts").unwrap();
    assert_eq!(channels[1].id, revised[0].id);
}

#[test]
fn accepts_basic_playlists_and_skips_xtream_movies_series_and_non_http_streams() {
    let body = "#EXTM3U\n#EXTINF:-1,News\nhttps://example.test/live/user/pass/42.m3u8\n\
                #EXTINF:-1 tvg-name=\"Unclosed title,Movie\nhttps://example.test/prefix/movie/user/pass/23.mkv\n\
                #EXTINF:-1,Episode\nhttps://example.test/series/user/pass/34.mp4\n\
                #EXTINF:-1,Local file\nfile:///example.ts";
    let channels = playlist(body).unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0].name, "News");
    assert!(channels[0].group.is_empty());
    assert!(channels[0].logo.is_none());
    assert_eq!(playlist("https://example.test/42.ts").unwrap().len(), 1);
}

#[test]
fn rejects_empty_malformed_and_hls_playlists() {
    for body in [
        "",
        "#EXTM3U\n",
        "<html>Unavailable</html>",
        "#EXTM3U\n#EXTINF:-1,Missing URL",
        "#EXTM3U\n#EXTINF:-1,Missing URL\n#EXTINF:-1,Next channel\n/live.ts",
        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\none.m3u8",
        "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\nsegment.ts",
    ] {
        assert!(playlist(body).is_err());
    }
}

#[test]
fn channel_identity_survives_token_rotation_and_uses_explicit_ids_when_present() {
    let first = playlist(
        "#EXTM3U\n#EXTINF:-1 tvg-id=game,SD\n/live?quality=sd&token=one\n\
         #EXTINF:-1 tvg-id=game,HD\n/live?quality=hd&token=one\n\
         #EXTINF:-1 channel-id=backup,Backup\n/one.ts",
    )
    .unwrap();
    let refreshed = playlist(
        "#EXTM3U\n#EXTINF:-1 tvg-id=game,SD\n/live?token=two&quality=sd&expires=2\n\
         #EXTINF:-1 tvg-id=game,HD\n/live?quality=hd&token=two\n\
         #EXTINF:-1 channel-id=backup,Backup renamed\n/two.ts",
    )
    .unwrap();
    assert_eq!(first.len(), refreshed.len());
    for (old, new) in first.iter().zip(&refreshed) {
        assert_eq!(old.id, new.id);
        assert_ne!(old.stream_url, new.stream_url);
    }
    assert_ne!(refreshed[0].id, refreshed[1].id);
}

#[test]
fn reports_ambiguous_identities_for_distinct_streams() {
    let body = "#EXTM3U\n#EXTINF:-1,One\n/live?token=one\n#EXTINF:-1,Two\n/live?token=two";
    let error = playlist(body).err().unwrap();
    assert!(
        error
            .to_string()
            .contains("distinct streams share a channel identity")
    );
}

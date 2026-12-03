use super::*;

#[test]
fn transport_probe_skips_partial_packets_and_rejects_other_payloads() {
    let mut transport = vec![0; 3 * TS_PACKET_SIZE];
    transport[29] = 0x47;
    transport[29 + TS_PACKET_SIZE] = 0x47;
    assert_eq!(transport_offset(&transport), Some(29));
    assert_eq!(transport_offset(&vec![b'<'; 3 * TS_PACKET_SIZE]), None);
}

#[test]
fn resolves_ffprobe_alongside_custom_ffmpeg() {
    assert_eq!(ffprobe_path("ffmpeg"), PathBuf::from("ffprobe"));
    assert_eq!(
        ffprobe_path("/opt/ffmpeg/bin/ffmpeg"),
        PathBuf::from("/opt/ffmpeg/bin/ffprobe")
    );
}

#[tokio::test]
async fn missing_ffprobe_returns_an_audio_warning() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("ffprobe");
    assert!(matches!(
        probe_media(&missing, b"").await,
        Err("Could not run ffprobe")
    ));
}

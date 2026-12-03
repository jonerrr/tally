use super::*;

#[test]
fn logo_fetches_are_limited_to_the_provider_and_configured_origins() {
    let provider = Url::parse("https://provider.example:8443/live").unwrap();
    let allowed = vec!["https://cdn.example".to_owned()];
    for path in ["/logo.png", "https://cdn.example/logo.png"] {
        let url = provider.join(path).unwrap();
        assert!(logo_allowed(&url, &provider.origin(), &allowed));
    }
    for location in [
        "https://provider.example/logo.png",
        "http://cdn.example/logo.png",
        "https://user@cdn.example/logo.png",
        "https://unlisted.example/logo.png",
    ] {
        let url = provider.join(location).unwrap();
        assert!(!logo_allowed(&url, &provider.origin(), &allowed));
    }
}

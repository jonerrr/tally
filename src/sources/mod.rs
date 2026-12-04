pub mod import;
mod m3u;
pub mod refresh;
pub(crate) mod xmltv;
mod xtream;

struct Channel {
    id: String,
    name: String,
    group: String,
    epg_id: String,
    logo: Option<String>,
    stream_url: String,
}

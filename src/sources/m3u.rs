use std::{collections::HashMap, io::BufRead};

use url::Url;

use super::Channel;

#[derive(Default)]
struct Metadata {
    channel_id: String,
    name: String,
    epg_id: String,
    logo: String,
    group: String,
}

impl Metadata {
    fn parse(mut fields: &str) -> crate::Result<Self> {
        let mut metadata = Self::default();
        loop {
            fields = fields.trim_start();
            if let Some(title) = fields.strip_prefix(',') {
                if !title.trim().is_empty() {
                    metadata.name = title.trim().to_owned();
                }
                return Ok(metadata);
            }
            if fields.is_empty() {
                return Err("M3U channel metadata is missing its title separator".into());
            }
            let end = fields.find(['=', ',', ' ', '\t']).unwrap_or(fields.len());
            let key = &fields[..end];
            fields = fields[end..].trim_start();
            let Some(value) = fields.strip_prefix('=') else {
                continue; // Duration or a standalone flag.
            };
            let value = value.trim_start();
            let (value, rest) = if value.starts_with(['"', '\'']) {
                value[1..]
                    .split_once(&value[..1])
                    .ok_or("Unclosed quote in M3U channel metadata")?
            } else {
                value.split_at(value.find([',', ' ', '\t']).unwrap_or(value.len()))
            };
            fields = rest;
            match key {
                "channel-id" => metadata.channel_id = value.trim().to_owned(),
                "tvg-name" => metadata.name = value.trim().to_owned(),
                "tvg-id" => metadata.epg_id = value.trim().to_owned(),
                "tvg-logo" => metadata.logo = value.trim().to_owned(),
                "group-title" => metadata.group = value.trim().to_owned(),
                _ => {}
            }
        }
    }

    fn into_channel(self, stream: Url, base: &Url, position: usize) -> Channel {
        let name = if self.name.is_empty() {
            format!("Channel {position}")
        } else {
            self.name
        };
        let logo = if self.logo.is_empty() {
            None
        } else {
            base.join(&self.logo)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https"))
        };
        Channel {
            id: channel_id(&self.channel_id, &stream),
            name,
            group: self.group,
            epg_id: self.epg_id,
            logo: logo.map(Into::into),
            stream_url: stream.into(),
        }
    }
}

fn channel_id(provider_id: &str, stream: &Url) -> String {
    if !provider_id.is_empty() {
        return format!("m3u-id-{}", blake3::hash(provider_id.as_bytes()));
    }

    let mut identity = stream.clone();
    identity.set_fragment(None);
    if stream.query().is_some() {
        identity.set_query(None);
        identity
            .query_pairs_mut()
            .extend_pairs(stream.query_pairs().filter(|(key, _)| {
                !matches!(
                    key.as_ref(),
                    "token" | "access_token" | "auth" | "expires" | "signature"
                )
            }));
        if identity.query() == Some("") {
            identity.set_query(None);
        }
    }
    format!("m3u-{}", blake3::hash(identity.as_str().as_bytes()))
}

pub(super) fn parse(input: impl BufRead, base: &Url) -> crate::Result<Vec<Channel>> {
    let mut channels: Vec<Channel> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut pending: Option<(usize, String)> = None;
    let mut group = String::new();
    let mut started = false;
    for (index, line) in input.lines().enumerate() {
        let line = line?;
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            continue;
        }
        if !started {
            started = true;
            if line.split_whitespace().next() == Some("#EXTM3U") {
                continue;
            }
            if !line.starts_with("http://") && !line.starts_with("https://") {
                return Err("Expected an M3U channel playlist".into());
            }
        }
        if line.starts_with("#EXT-X-") {
            return Err(
                "M3U_URL points to an HLS stream manifest. Supply the channel playlist URL".into(),
            );
        }
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            if let Some((line_number, _)) = &pending {
                return Err(format!("M3U line {line_number}: missing channel URL").into());
            }
            pending = Some((index + 1, info.to_owned()));
            group.clear();
        } else if let Some(value) = line.strip_prefix("#EXTGRP:") {
            if pending.is_some() {
                group = value.trim().to_owned();
            }
        } else if !line.starts_with('#') {
            let info = pending.take();
            let stream = if info.is_some() {
                base.join(line)
            } else {
                Url::parse(line)
            };
            let Ok(stream) = stream else { continue };
            if !matches!(stream.scheme(), "http" | "https") || is_xtream_vod(&stream) {
                continue;
            }
            let metadata = match info {
                Some((line_number, info)) => {
                    let mut metadata = Metadata::parse(&info)
                        .map_err(|error| format!("M3U line {line_number}: {error}"))?;
                    if metadata.group.is_empty() {
                        metadata.group = std::mem::take(&mut group);
                    }
                    metadata
                }
                None => Metadata::default(),
            };
            let channel = metadata.into_channel(stream, base, channels.len() + 1);
            if let Some(&position) = positions.get(&channel.id) {
                if channels[position].stream_url != channel.stream_url {
                    return Err(format!(
                        "M3U line {}: distinct streams share a channel identity; supply a unique channel-id for each stream",
                        index + 1
                    )
                    .into());
                }
                continue;
            }
            positions.insert(channel.id.clone(), channels.len());
            channels.push(channel);
        }
    }
    if pending.is_some() {
        return Err("The M3U playlist ended before its last channel URL".into());
    }
    if channels.is_empty() {
        return Err("The M3U playlist contains no HTTP(S) live channels".into());
    }
    Ok(channels)
}

fn is_xtream_vod(stream: &Url) -> bool {
    matches!(
        stream
            .path_segments()
            .and_then(|mut parts| parts.nth_back(3)),
        Some("movie" | "series")
    )
}

#[cfg(test)]
#[path = "../tests/m3u.rs"]
mod tests;

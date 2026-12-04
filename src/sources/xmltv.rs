use std::io::{BufRead, Cursor, Read};

use jiff::{Timestamp, civil::DateTime, tz::Offset};
use quick_xml::encoding::DecodingReader;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

pub struct GuideChannel {
    pub id: String,
    pub name: String,
}

pub struct GuideProgramme {
    pub guide_id: String,
    pub start: i64,
    pub stop: i64,
    pub title: String,
}

pub fn timestamp(value: &str) -> Option<i64> {
    let value = value.trim();
    let (date, zone) = value.split_at_checked(14)?;
    let zone = zone.trim();
    if matches!(zone, "" | "Z" | "UTC" | "GMT") {
        let civil = DateTime::strptime("%Y%m%d%H%M%S", date).ok()?;
        return Some(Offset::UTC.to_timestamp(civil).ok()?.as_second());
    }
    // XMLTV uses ±HHMM. Accept the colon form used by some feeds as well.
    let format = if zone.contains(':') {
        "%Y%m%d%H%M%S %:z"
    } else {
        "%Y%m%d%H%M%S %z"
    };
    Some(Timestamp::strptime(format, value).ok()?.as_second())
}

pub fn is_status_title(title: &str) -> bool {
    let title = crate::catalog::normalized(title);
    let title = title.trim_end_matches(['.', '!', ':']).trim_end();
    matches!(
        title,
        "no event"
            | "no event today"
            | "no scheduled event"
            | "no game"
            | "no game today"
            | "no scheduled game"
            | "no match"
            | "no match today"
            | "no scheduled match"
            | "signing off"
    ) || title.strip_prefix("live in ").is_some_and(|rest| {
        let after_digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        if after_digits.len() == rest.len() {
            return false;
        }
        let after_space = after_digits.trim_start();
        [
            "days", "day", "hours", "hour", "hrs", "hr", "h", "minutes", "minute", "mins", "min",
            "m", "seconds", "second", "secs", "sec", "s",
        ]
        .iter()
        .any(|unit| {
            after_space
                .strip_prefix(unit)
                .is_some_and(|tail| !tail.starts_with(|c: char| c.is_ascii_alphabetic()))
        })
    })
}

pub fn read<R: BufRead>(
    input: R,
    mut insert: impl FnMut(GuideChannel) -> crate::Result<()>,
    mut insert_programme: impl FnMut(GuideProgramme) -> crate::Result<()>,
    cutoff: i64,
) -> crate::Result<bool> {
    let mut reader = stream_reader(input)?;
    let mut event = Vec::new();
    let mut text = Vec::new();
    let mut depth = 0_usize;
    let mut version = XmlVersion::Implicit1_0;
    let mut saw_tv = false;
    let mut current: Option<GuideChannel> = None;
    let mut channels = 0;
    let mut has_programmes = false;

    loop {
        event.clear();
        let next = reader
            .read_event_into(&mut event)
            .map_err(|_| "Malformed XMLTV document")?;
        match next {
            Event::Decl(declaration) => {
                version = declaration
                    .xml_version()
                    .map_err(|_| "Invalid XMLTV version")?;
            }
            Event::Start(element) => {
                match (depth, element.local_name().as_ref()) {
                    (0, "tv") if !saw_tv => saw_tv = true,
                    (0, _) => return Err("Expected an XMLTV document with a single tv root".into()),
                    (1, "channel") => {
                        current = attribute(version, &element, "id")?.map(|id| GuideChannel {
                            id,
                            name: String::new(),
                        });
                    }

                    (1, "programme") => {
                        has_programmes = true;
                        let channel = attribute(version, &element, "channel")?;
                        let start = attribute(version, &element, "start")?
                            .and_then(|value| timestamp(&value));
                        let stop = attribute(version, &element, "stop")?
                            .and_then(|value| timestamp(&value));
                        text.clear();
                        if let (Some(guide_id), Some(start), Some(stop)) = (channel, start, stop)
                            && stop > start
                            && stop > cutoff
                        {
                            let title = programme_title(&mut reader, version, &mut text)?;
                            if let Some(title) = title.filter(|title| !is_status_title(title)) {
                                insert_programme(GuideProgramme {
                                    guide_id,
                                    start,
                                    stop,
                                    title,
                                })?;
                            }
                        } else {
                            reader
                                .read_to_end_into(element.name(), &mut text)
                                .map_err(|_| "Malformed XMLTV programme")?;
                        }
                        continue;
                    }

                    (2, "display-name")
                        if current.as_ref().is_some_and(|row| row.name.is_empty()) =>
                    {
                        text.clear();
                        let name = element_text(&mut reader, version, &mut text)?;
                        if let Some(row) = &mut current {
                            row.name = name;
                        }
                        continue;
                    }
                    _ => {}
                }
                depth += 1;
            }
            Event::Empty(element) => match (depth, element.local_name().as_ref()) {
                (0, "tv") if !saw_tv => saw_tv = true,
                (0, _) => return Err("Expected an XMLTV document with a single tv root".into()),
                (1, "channel") => {
                    if let Some(id) = attribute(version, &element, "id")? {
                        insert(GuideChannel {
                            id,
                            name: String::new(),
                        })?;
                        channels += 1;
                    }
                }

                _ => {}
            },
            Event::End(element) => {
                if depth == 2
                    && element.local_name().as_ref() == "channel"
                    && let Some(row) = current.take()
                {
                    insert(row)?;
                    channels += 1;
                }
                depth = depth
                    .checked_sub(1)
                    .ok_or("Malformed XMLTV closing element")?;
            }
            Event::Text(content) if depth == 0 && !content.trim_ascii().is_empty() => {
                return Err("Unexpected text outside the XMLTV tv element".into());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !saw_tv || depth != 0 || channels == 0 {
        return Err("The XMLTV guide has no complete channel list".into());
    }
    Ok(has_programmes)
}

pub(crate) fn stream_reader(mut input: impl BufRead) -> crate::Result<Reader<impl BufRead>> {
    // Read the declaration before decoding so the decoder uses the declared
    // encoding even when its first buffer also contains bytes from the body.
    let mut prefix = Vec::new();
    (&mut input).take(6).read_to_end(&mut prefix)?;
    let encoding = if prefix.starts_with(b"<?xml")
        && matches!(prefix.get(5), Some(b' ' | b'\t' | b'\r' | b'\n'))
    {
        input.read_until(b'>', &mut prefix)?;
        match Reader::from_reader(prefix.as_slice()).read_event()? {
            Event::Decl(declaration) => declaration.encoder(),
            _ => None,
        }
    } else {
        None
    };
    let mut decoded = DecodingReader::new(Cursor::new(prefix).chain(input));
    if let Some(encoding) = encoding {
        decoded.set_encoding(encoding);
    }
    Ok(Reader::from_reader(decoded))
}

fn programme_title<R: BufRead>(
    reader: &mut Reader<R>,
    version: XmlVersion,
    buffer: &mut Vec<u8>,
) -> crate::Result<Option<String>> {
    let mut depth = 0;
    let mut title = None;
    loop {
        buffer.clear();
        match reader
            .read_event_into(buffer)
            .map_err(|_| "Malformed XMLTV programme")?
        {
            Event::Start(element)
                if depth == 0 && element.local_name().as_ref() == "title" && title.is_none() =>
            {
                let value = programme_title_text(reader, version, buffer)?;
                if !value.is_empty() {
                    title = Some(value);
                }
            }
            Event::Start(_) => depth += 1,
            Event::End(_) if depth == 0 => return Ok(title),
            Event::End(_) => depth -= 1,
            Event::Eof => return Err("Malformed XMLTV programme".into()),
            _ => {}
        }
    }
}

pub(crate) fn push_lenient_ref(output: &mut String, reference: &BytesRef<'_>) -> crate::Result<()> {
    if let Some(character) = reference
        .resolve_char_ref()
        .map_err(|_| "Invalid XMLTV entity")?
    {
        output.push(character);
    } else {
        let entity = reference.as_ref();
        if let Some(text) = quick_xml::escape::resolve_xml_entity(entity) {
            output.push_str(text);
        } else if entity == "nbsp" {
            output.push(' ');
        } else {
            output.push('&');
            output.push_str(entity);
            output.push(';');
        }
    }
    Ok(())
}

fn programme_title_text<R: BufRead>(
    reader: &mut Reader<R>,
    version: XmlVersion,
    buffer: &mut Vec<u8>,
) -> crate::Result<String> {
    let mut text = String::new();
    let mut depth = 0_usize;
    loop {
        buffer.clear();
        match reader
            .read_event_into(buffer)
            .map_err(|_| "Malformed XMLTV programme")?
        {
            Event::Text(value) => text.push_str(&value.xml_content(version)),
            Event::CData(value) => text.push_str(&value.xml_content(version)),
            Event::GeneralRef(reference) => push_lenient_ref(&mut text, &reference)?,
            Event::Start(_) => depth += 1,
            Event::End(_) if depth == 0 => return Ok(text.trim().to_owned()),
            Event::End(_) => depth -= 1,
            Event::Eof => return Err("Malformed XMLTV programme".into()),
            _ => {}
        }
    }
}

fn element_text<R: BufRead>(
    reader: &mut Reader<R>,
    version: XmlVersion,
    buffer: &mut Vec<u8>,
) -> crate::Result<String> {
    let mut name = String::new();
    loop {
        buffer.clear();
        match reader
            .read_event_into(buffer)
            .map_err(|_| "Malformed XMLTV text element")?
        {
            Event::Text(text) => name.push_str(&text.xml_content(version)),
            Event::CData(text) => name.push_str(&text.xml_content(version)),
            Event::GeneralRef(reference) => {
                if let Some(character) = reference
                    .resolve_char_ref()
                    .map_err(|_| "Invalid XMLTV entity")?
                {
                    name.push(character);
                } else {
                    let text = quick_xml::escape::resolve_xml_entity(reference.as_ref())
                        .ok_or("Unknown XMLTV entity")?;
                    name.push_str(text);
                }
            }
            Event::End(_) => return Ok(name.trim().to_owned()),
            Event::Comment(_) | Event::PI(_) => {}
            _ => return Err("Malformed XMLTV text element".into()),
        }
    }
}

pub fn attribute(
    version: XmlVersion,
    element: &BytesStart<'_>,
    key: &str,
) -> crate::Result<Option<String>> {
    let value = element
        .try_get_attribute(key)
        .map_err(|_| "Invalid XMLTV attribute")?;
    value
        .map(|value| {
            value
                .normalized_value(version)
                .map(|value| value.into_owned())
                .map_err(|_| "Invalid XMLTV attribute value".into())
        })
        .transpose()
        .map(|value| value.filter(|value| !value.is_empty()))
}

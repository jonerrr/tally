use std::io::BufRead;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

pub struct GuideChannel {
    pub id: String,
    pub name: String,
}

pub fn read<R: BufRead>(
    input: R,
    mut insert: impl FnMut(GuideChannel) -> crate::Result<()>,
) -> crate::Result<()> {
    let mut reader = Reader::from_reader(input);
    let mut event = Vec::new();
    let mut text = Vec::new();
    let mut depth = 0_usize;
    let mut version = XmlVersion::Implicit1_0;
    let mut saw_tv = false;
    let mut current: Option<GuideChannel> = None;
    let mut channels = 0;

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
                    (0, b"tv") if !saw_tv => saw_tv = true,
                    (0, _) => return Err("Expected an XMLTV document with a single tv root".into()),
                    (1, b"channel") => {
                        current =
                            attribute(version, &reader, &element, b"id")?.map(|id| GuideChannel {
                                id,
                                name: String::new(),
                            })
                    }

                    (2, b"display-name")
                        if current.as_ref().is_some_and(|row| row.name.is_empty()) =>
                    {
                        text.clear();
                        let name = display_name(&mut reader, version, &mut text)?;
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
                (0, b"tv") if !saw_tv => saw_tv = true,
                (0, _) => return Err("Expected an XMLTV document with a single tv root".into()),
                (1, b"channel") => {
                    if let Some(id) = attribute(version, &reader, &element, b"id")? {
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
                    && element.local_name().as_ref() == b"channel"
                    && let Some(row) = current.take()
                {
                    insert(row)?;
                    channels += 1;
                }
                depth = depth
                    .checked_sub(1)
                    .ok_or("Malformed XMLTV closing element")?;
            }
            Event::Text(content)
                if depth == 0 && !content.as_ref().iter().all(u8::is_ascii_whitespace) =>
            {
                return Err("Unexpected text outside the XMLTV tv element".into());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !saw_tv || depth != 0 || channels == 0 {
        return Err("The XMLTV guide has no complete channel list".into());
    }
    Ok(())
}

fn display_name<R: BufRead>(
    reader: &mut Reader<R>,
    version: XmlVersion,
    buffer: &mut Vec<u8>,
) -> crate::Result<String> {
    let mut name = String::new();
    loop {
        buffer.clear();
        match reader
            .read_event_into(buffer)
            .map_err(|_| "Malformed XMLTV display name")?
        {
            Event::Text(text) => name.push_str(
                &text
                    .xml_content(version)
                    .map_err(|_| "Invalid XMLTV display name encoding")?,
            ),
            Event::CData(text) => name.push_str(
                &text
                    .xml_content(version)
                    .map_err(|_| "Invalid XMLTV display name encoding")?,
            ),
            Event::GeneralRef(reference) => {
                if let Some(character) = reference
                    .resolve_char_ref()
                    .map_err(|_| "Invalid XMLTV display name entity")?
                {
                    name.push(character);
                } else {
                    let entity = reference
                        .decode()
                        .map_err(|_| "Invalid XMLTV display name entity")?;
                    let text = quick_xml::escape::resolve_xml_entity(&entity)
                        .ok_or("Unknown XMLTV display name entity")?;
                    name.push_str(text);
                }
            }
            Event::End(_) => return Ok(name.trim().to_owned()),
            Event::Comment(_) | Event::PI(_) => {}
            _ => return Err("Malformed XMLTV display name".into()),
        }
    }
}

fn attribute<R: BufRead>(
    version: XmlVersion,
    reader: &Reader<R>,
    element: &BytesStart<'_>,
    key: &[u8],
) -> crate::Result<Option<String>> {
    let value = element
        .try_get_attribute(key)
        .map_err(|_| "Invalid XMLTV attribute")?;
    value
        .map(|value| {
            value
                .decoded_and_normalized_value(version, reader.decoder())
                .map(|value| value.into_owned())
                .map_err(|_| "Invalid XMLTV attribute value".into())
        })
        .transpose()
        .map(|value| value.filter(|value| !value.is_empty()))
}

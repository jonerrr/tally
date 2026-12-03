use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer, XmlVersion, escape::escape};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use tempfile::NamedTempFile;
use uuid::Uuid;

use super::published::{Channel, Publication, PublishRequest, PublishedLineup};
use super::unpublished;
use crate::catalog;
use crate::sources::import::{GUIDE_LIMIT, decoded_reader};
use crate::{PublishConflict, UserError};

#[derive(Serialize)]
pub struct PublishReport {
    pub channels: usize,
    pub channels_with_programs: usize,
    pub programs: usize,
}

pub fn preview(
    data_dir: &Path,
    selection: unpublished::Selection,
) -> crate::Result<Vec<unpublished::UnpublishedChannel>> {
    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let channels = unpublished::replace(&transaction, selection)?;
    transaction.rollback()?;
    Ok(channels)
}

pub(super) fn publish(
    data_dir: &Path,
    previous: Option<&PublishedLineup>,
    request: PublishRequest,
) -> crate::Result<(Publication, PublishReport)> {
    if request.previous.as_ref() != previous {
        return Err(PublishConflict.into());
    }
    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let saved = unpublished::current_selection(&transaction)?;
    let channels = if saved == request.selection {
        unpublished::load(&transaction)?
    } else if saved == request.draft {
        unpublished::replace(&transaction, request.selection)?
    } else {
        return Err(PublishConflict.into());
    };
    let lineup = publication_lineup(channels)?;
    if lineup != request.expected {
        return Err(PublishConflict.into());
    }
    if lineup.channels.is_empty() && previous.is_none() {
        return Err(UserError("Add at least one channel before publishing".into()).into());
    }
    let upstream = if lineup.channels.is_empty() {
        None
    } else {
        open_source_guide(&transaction, data_dir)?
    };
    transaction.commit()?;
    persist_publication(data_dir, lineup, upstream)
}

fn publication_lineup(
    channels: Vec<unpublished::UnpublishedChannel>,
) -> crate::Result<PublishedLineup> {
    if let Some(channel) = channels.iter().find(|channel| !channel.available) {
        return Err(UserError(format!(
            "Channel {} is missing from the source catalog",
            channel.number
        ))
        .into());
    }

    let channels = channels
        .into_iter()
        .map(|channel| Channel {
            id: channel.id,
            number: channel.number,
            name: channel.name,
            category: channel.category,
            has_logo: channel.has_logo,
            guide_id: channel.guide_id,
        })
        .collect::<Vec<_>>();
    Ok(PublishedLineup { channels })
}

fn persist_publication(
    data_dir: &Path,
    lineup: PublishedLineup,
    upstream: Option<File>,
) -> crate::Result<(Publication, PublishReport)> {
    let published = data_dir.join("published");
    fs::create_dir_all(&published)?;
    let publication = Publication {
        lineup,
        programs_revision: Some(Uuid::new_v4().to_string()),
    };
    let lineup = &publication.lineup;

    let mut programs_stage = NamedTempFile::new_in(&published)?;
    let (covered, programs) = {
        let mut guide = BufWriter::new(programs_stage.as_file_mut());
        let stats = write_mapped_programs(
            &mut guide,
            lineup.channels.iter().map(|channel| {
                (
                    channel.number.as_str(),
                    channel.guide_id.as_deref(),
                    channel.category.as_deref(),
                )
            }),
            upstream,
        )?;
        guide.flush()?;
        stats
    };
    programs_stage.as_file().sync_all()?;

    let mut lineup_stage = NamedTempFile::new_in(&published)?;
    {
        let mut output = BufWriter::new(lineup_stage.as_file_mut());
        serde_json::to_writer_pretty(&mut output, &publication)?;
        writeln!(output)?;
        output.flush()?;
    }
    lineup_stage.as_file().sync_all()?;

    let report = PublishReport {
        channels: lineup.channels.len(),
        channels_with_programs: covered.len(),
        programs,
    };
    let programs_path = publication.programs_path(data_dir);
    programs_stage.persist_noclobber(&programs_path)?;
    let activate = || -> crate::Result<()> {
        File::open(&published)?.sync_all()?;
        lineup_stage.persist(published.join("lineup.json"))?;
        Ok(())
    };
    if let Err(error) = activate() {
        let _ = fs::remove_file(programs_path);
        return Err(error);
    }
    Ok((publication, report))
}

pub(super) fn refresh_published_guide(
    data_dir: &Path,
    publication: &Publication,
) -> crate::Result<Option<usize>> {
    let lineup = &publication.lineup;
    if lineup.channels.is_empty() {
        return Ok(None);
    }
    let published = data_dir.join("published");
    fs::create_dir_all(&published)?;

    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let upstream = open_source_guide(&transaction, data_dir)?
        .ok_or("The source has no imported XMLTV guide")?;
    transaction.commit()?;

    let programs_path = publication.programs_path(data_dir);
    let mut stage = NamedTempFile::new_in(&published)?;
    let total = {
        let mut guide = BufWriter::new(stage.as_file_mut());
        let mappings = lineup.channels.iter().map(|channel| {
            (
                channel.number.as_str(),
                channel.guide_id.as_deref(),
                channel.category.as_deref(),
            )
        });
        let (covered, programs) = write_mapped_programs(&mut guide, mappings, Some(upstream))?;
        if programs == 0 {
            return Err(
                "The refreshed XMLTV guide has no program listings for the published channels"
                    .into(),
            );
        }
        let missing = lineup
            .channels
            .iter()
            .map(|channel| channel.number.as_str())
            .filter(|number| !covered.contains(number))
            .map(|number| (number, vec![(number, None)]))
            .collect::<HashMap<_, _>>();
        let retained = if missing.is_empty() {
            0
        } else {
            let old = File::open(&programs_path)?;
            let wrapped = BufReader::new(b"<tv>".chain(old).chain(&b"</tv>"[..]));
            copy_programs(wrapped, &mut guide, &missing)?.1
        };
        guide.flush()?;
        programs + retained
    };
    stage.as_file().sync_all()?;
    stage.persist(programs_path)?;
    Ok(Some(total))
}

fn open_source_guide(connection: &Connection, data_dir: &Path) -> crate::Result<Option<File>> {
    let guide_revision: Option<String> = connection
        .query_row("SELECT guide_revision FROM state WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?
        .flatten();
    match guide_revision {
        Some(revision) => {
            let revision = Uuid::parse_str(&revision)?;
            Ok(Some(File::open(
                data_dir.join("guides").join(format!("{revision}.xmltv")),
            )?))
        }
        None => Ok(None),
    }
}

pub fn guide_header(channels: &[Channel], image_origin: Option<&str>) -> std::io::Result<Vec<u8>> {
    let mut output = Vec::new();
    writeln!(
        output,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tv generator-info-name=\"Tally\">"
    )?;
    for channel in channels {
        let number = &channel.number;
        let name = escape(&channel.name);
        write!(
            output,
            "  <channel id=\"{number}\"><display-name>{name}</display-name><display-name>{number}</display-name>"
        )?;
        if let Some(origin) = image_origin.filter(|_| channel.has_logo) {
            let logo = crate::images::logo_url(origin, &channel.id);
            writeln!(output, "<icon src=\"{}\"/></channel>", escape(&logo))?;
        } else {
            writeln!(output, "</channel>")?;
        }
    }
    Ok(output)
}

fn write_mapped_programs<'a>(
    output: &mut impl Write,
    mappings: impl Iterator<Item = (&'a str, Option<&'a str>, Option<&'a str>)>,
    upstream: Option<File>,
) -> crate::Result<(HashSet<&'a str>, usize)> {
    let mut targets_by_guide: HashMap<&str, Vec<(&'a str, Option<&'a str>)>> = HashMap::new();
    for (number, id, category) in mappings {
        if let Some(id) = id {
            targets_by_guide
                .entry(id)
                .or_default()
                .push((number, category));
        }
    }

    let stats = if let Some(upstream) = upstream {
        let mut input = decoded_reader(upstream, GUIDE_LIMIT)?;
        let stats = copy_programs(&mut input, &mut *output, &targets_by_guide)?;
        if input.into_inner().limit() == 0 {
            return Err("The decoded XMLTV guide exceeds the size limit".into());
        }
        stats
    } else {
        (HashSet::new(), 0)
    };
    Ok(stats)
}

fn copy_programs<'a, R: BufRead, W: Write>(
    input: R,
    output: W,
    targets_by_guide: &HashMap<&str, Vec<(&'a str, Option<&'a str>)>>,
) -> crate::Result<(HashSet<&'a str>, usize)> {
    let mut reader = Reader::from_reader(input);
    let mut writer = Writer::new(output);
    let mut event_buffer = Vec::new();
    let mut program_buffer = Vec::new();
    let mut depth = 0_usize;
    let mut saw_tv = false;
    let mut version = XmlVersion::Implicit1_0;
    let mut exported_channels = HashSet::new();
    let mut total = 0;

    loop {
        event_buffer.clear();
        let event = reader
            .read_event_into(&mut event_buffer)
            .map_err(|_| "Malformed XMLTV archive")?;
        match event {
            Event::Decl(declaration) => {
                version = declaration
                    .xml_version()
                    .map_err(|_| "Invalid XMLTV version")?
            }
            Event::Start(start) if depth == 0 => {
                if saw_tv || start.local_name().as_ref() != b"tv" {
                    return Err("Expected an XMLTV archive with a single tv root".into());
                }
                saw_tv = true;
                depth = 1;
            }
            Event::Start(start) if depth == 1 && start.local_name().as_ref() == b"programme" => {
                let decoder = reader.decoder();
                let channel = start
                    .try_get_attribute("channel")
                    .map_err(|_| "Invalid XMLTV program channel")?;
                if let Some(channel) = channel {
                    let guide_id = channel
                        .decoded_and_normalized_value(version, decoder)
                        .map_err(|_| "Invalid XMLTV program channel")?;
                    if let Some(targets) = targets_by_guide.get(guide_id.as_ref()) {
                        let mut shared_start = BytesStart::new("programme");
                        for attribute in start.attributes() {
                            let attribute =
                                attribute.map_err(|_| "Invalid XMLTV program attribute")?;
                            if attribute.key.as_ref() != b"channel" {
                                let name = decoder
                                    .decode(attribute.key.as_ref())
                                    .map_err(|_| "Invalid XMLTV program attribute name")?;
                                let value = attribute
                                    .decoded_and_normalized_value(version, decoder)
                                    .map_err(|_| "Invalid XMLTV program attribute value")?;
                                shared_start.push_attribute((name.as_ref(), value.as_ref()));
                            }
                        }
                        program_buffer.clear();
                        let content = reader
                            .read_text_into(start.name(), &mut program_buffer)
                            .map_err(|_| "Malformed XMLTV program")?;
                        let content = content
                            .decode()
                            .map_err(|_| "Invalid XMLTV program encoding")?;
                        for &(number, category) in targets {
                            let mut start = shared_start.borrow();
                            start.push_attribute(("channel", number));
                            writer.write_event(Event::Start(start))?;
                            writer.get_mut().write_all(content.as_bytes())?;
                            if let Some(category) = category
                                && !has_category_value(&content, category)
                            {
                                write!(
                                    writer.get_mut(),
                                    "<category lang=\"en\">{}</category>",
                                    escape(category)
                                )?;
                            }
                            writer.write_event(Event::End(shared_start.to_end()))?;
                            writeln!(writer.get_mut())?;
                            exported_channels.insert(number);
                            total += 1;
                        }
                        continue;
                    }
                }
                depth += 1;
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.checked_sub(1).ok_or("Malformed XMLTV archive")?,
            Event::Eof => break,
            _ => {}
        }
    }
    if !saw_tv || depth != 0 {
        return Err("Incomplete XMLTV archive".into());
    }
    Ok((exported_channels, total))
}

fn has_category_value(content: &str, expected: &str) -> bool {
    let mut reader = Reader::from_str(content);
    let mut depth = 0_usize;
    let mut in_category = false;
    let mut text = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                if depth == 0 && element.local_name().as_ref() == b"category" {
                    in_category = true;
                    text.clear();
                }
                depth += 1;
            }
            Ok(Event::Text(value)) if in_category => {
                if let Ok(decoded) = value.xml_content(XmlVersion::Implicit1_0) {
                    text.push_str(&decoded);
                }
            }
            Ok(Event::CData(value)) if in_category => {
                if let Ok(decoded) = value.xml_content(XmlVersion::Implicit1_0) {
                    text.push_str(&decoded);
                }
            }
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
                if depth == 0 && in_category {
                    in_category = false;
                    if text.trim().eq_ignore_ascii_case(expected) {
                        return true;
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => return false,
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "../tests/publishing.rs"]
mod tests;

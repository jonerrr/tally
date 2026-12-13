use super::events::{self, Candidate, Listing, Pool, ScheduledSlot, Source};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Writer, XmlVersion, escape::escape};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use tempfile::NamedTempFile;
use uuid::Uuid;

use super::published::{Channel, Publication, PublishRequest, PublishedLineup};
use super::unpublished;
use crate::catalog;
use crate::sources::{
    import::{GUIDE_LIMIT, decoded_reader},
    xmltv,
};
use crate::{PublishConflict, UserError};

#[derive(Serialize)]
pub struct PublishReport {
    pub channels: usize,
    pub channels_with_programs: usize,
    pub programs: usize,
}

#[derive(Serialize)]
pub struct Preview {
    pub groups: Vec<unpublished::UnpublishedGroup>,
    pub lineup: PublishedLineup,
    pub guide_revision: Option<String>,
    pub schedules: HashMap<String, Vec<Listing>>,
}

pub fn preview(
    data_dir: &Path,
    selection: unpublished::Selection,
    previous: Option<super::published::LineupSnapshot>,
) -> crate::Result<Preview> {
    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let groups = unpublished::replace(&transaction, selection)?;
    let lineup = publication_lineup(&groups)?;
    let guide_revision = guide_revision(&transaction)?;
    let upstream = if lineup.pools.is_empty() {
        None
    } else {
        open_source_guide(&transaction, data_dir)?
    };
    transaction.rollback()?;
    let schedules = if let Some(file) = upstream {
        preview_pool_schedules(&lineup.pools, file, previous.as_ref().map(|p| p.0.as_ref()))?
    } else {
        HashMap::new()
    };
    Ok(Preview {
        groups,
        lineup,
        guide_revision,
        schedules,
    })
}

pub(super) fn publish(
    data_dir: &Path,
    previous: Option<&Publication>,
    request: PublishRequest,
) -> crate::Result<(Publication, PublishReport)> {
    if request.previous.as_ref() != previous.map(|p| &p.lineup) {
        return Err(PublishConflict.into());
    }
    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if guide_revision(&transaction)? != request.guide_revision {
        return Err(PublishConflict.into());
    }
    let saved = unpublished::current_selection(&transaction)?;
    let channels = if saved == request.selection {
        unpublished::load(&transaction)?
    } else if saved == request.draft {
        unpublished::replace(&transaction, request.selection)?
    } else {
        return Err(PublishConflict.into());
    };
    let lineup = publication_lineup(&channels)?;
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
    persist_publication(data_dir, lineup, upstream, previous, false)
}

fn event_pool(group: &unpublished::UnpublishedGroup) -> Option<Pool> {
    Some(Pool {
        id: group.id.clone(),
        start_number: group.start_number,
        settings: group.pool.clone()?,
        sources: group
            .entries
            .iter()
            .map(|entry| Source {
                id: entry.id.clone(),
                guide_id: entry.guide_id.clone(),
                category: entry.category.clone(),
            })
            .collect(),
    })
}

fn publication_lineup(groups: &[unpublished::UnpublishedGroup]) -> crate::Result<PublishedLineup> {
    // The draft query returns groups ordered by starting number.
    let mut channels = Vec::new();
    let mut pools = Vec::new();
    for group in groups {
        for entry in &group.entries {
            if !entry.available {
                return Err(UserError(format!(
                    "Channel {} ({}) is missing from the source catalog",
                    entry.number, entry.name
                ))
                .into());
            }
        }
        if let Some(pool) = event_pool(group) {
            let identity = blake3::hash(group.id.as_bytes());
            let has_logo = group.entries.iter().any(|entry| entry.has_logo);
            for index in 0..pool.settings.slots {
                channels.push(Channel {
                    pool_id: Some(group.id.clone()),
                    id: format!("pool-{identity}-{index}"),
                    number: (group.start_number + index).to_string(),
                    name: format!("{} {}", group.name, index + 1),
                    category: None,
                    has_logo,
                    guide_id: None,
                });
            }
            pools.push(pool);
            continue;
        }
        for entry in &group.entries {
            channels.push(Channel {
                pool_id: None,
                id: entry.id.clone(),
                number: entry.number.clone(),
                name: entry.name.clone(),
                category: entry.category.clone(),
                has_logo: entry.has_logo,
                guide_id: entry.guide_id.clone(),
            });
        }
    }
    Ok(PublishedLineup { channels, pools })
}

fn persist_publication(
    data_dir: &Path,
    lineup: PublishedLineup,
    upstream: Option<File>,
    previous: Option<&Publication>,
    refresh: bool,
) -> crate::Result<(Publication, PublishReport)> {
    let published = data_dir.join("published");
    fs::create_dir_all(&published)?;
    let mut publication = Publication {
        schedule: HashMap::new(),
        lineup,
        programs_revision: Uuid::new_v4().to_string(),
    };
    let lineup = &publication.lineup;

    let mut programs_stage = NamedTempFile::new_in(&published)?;
    let stats = {
        let mut guide = BufWriter::new(programs_stage.as_file_mut());
        let mut stats = write_mapped_programs(
            &mut guide,
            &lineup.channels,
            &lineup.pools,
            upstream,
            previous,
        )?;
        if let Some(previous) = previous.filter(|_| refresh) {
            if stats.total == 0 && (lineup.pools.is_empty() || !stats.saw_program) {
                return Err(
                    "The refreshed XMLTV guide has no program listings for the published channels"
                        .into(),
                );
            }
            let missing = lineup
                .channels
                .iter()
                .filter(|channel| {
                    channel.pool_id.is_none() && !stats.covered.contains(channel.number.as_str())
                })
                .map(|channel| {
                    let number = channel.number.as_str();
                    (
                        number,
                        vec![ProgramTarget {
                            number,
                            category: None,
                        }],
                    )
                })
                .collect::<HashMap<_, _>>();
            let retained = if missing.is_empty() {
                0
            } else {
                let old = File::open(previous.programs_path(data_dir))?;
                let wrapped = BufReader::new(b"<tv>".chain(old).chain(&b"</tv>"[..]));
                copy_programs(wrapped, &mut guide, &missing, &mut [])?.total
            };

            stats.total += retained;
        }
        for event in stats.schedules.drain().flat_map(|(_, listings)| listings) {
            if let Some(number) = event.number {
                publication
                    .schedule
                    .entry(number)
                    .or_default()
                    .push(ScheduledSlot {
                        source: event.source,
                        start: event.start,
                        stop: event.stop,
                    });
            }
        }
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
        channels_with_programs: stats.covered.len(),
        programs: stats.total,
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
) -> crate::Result<Option<(Publication, usize)>> {
    let lineup = &publication.lineup;
    if lineup.channels.is_empty() {
        return Ok(None);
    }
    let mut connection = catalog::open(data_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let upstream = open_source_guide(&transaction, data_dir)?
        .ok_or("The source has no imported XMLTV guide")?;
    transaction.commit()?;

    let (next, report) = persist_publication(
        data_dir,
        lineup.clone(),
        Some(upstream),
        Some(publication),
        true,
    )?;
    Ok(Some((next, report.programs)))
}

fn guide_revision(connection: &Connection) -> crate::Result<Option<String>> {
    Ok(connection
        .query_row("SELECT guide_revision FROM state WHERE id = 1", [], |row| {
            row.get::<_, Option<String>>(0)
        })
        .optional()?
        .flatten())
}

fn open_source_guide(connection: &Connection, data_dir: &Path) -> crate::Result<Option<File>> {
    match guide_revision(connection)? {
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

struct ProgramTarget<'a> {
    number: &'a str,
    category: Option<&'a str>,
}

#[derive(Default)]
struct ProgramStats {
    covered: HashSet<String>,
    total: usize,
    schedules: HashMap<String, Vec<Listing>>,
    saw_program: bool,
}

fn preview_pool_schedules(
    pools: &[Pool],
    upstream: File,
    previous: Option<&Publication>,
) -> crate::Result<HashMap<String, Vec<Listing>>> {
    let mut input = decoded_reader(upstream, GUIDE_LIMIT)?;
    let mut planners = pools
        .iter()
        .map(|pool| Planner::new(pool, false))
        .collect::<crate::Result<Vec<_>>>()?;
    copy_programs(
        &mut input,
        &mut std::io::sink(),
        &HashMap::new(),
        &mut planners,
    )?;
    if input.into_inner().limit() == 0 {
        return Err("The decoded XMLTV guide exceeds the size limit".into());
    }
    Ok(planners
        .into_iter()
        .map(|planner| {
            let pool = planner.pool;
            let previous_slots = previous
                .map(|p| p.assignments(&pool.id))
                .unwrap_or_default();
            let listings = events::schedule(pool, planner.candidates, &previous_slots)
                .into_iter()
                .map(|event| event.listing)
                .collect();
            (pool.id.clone(), listings)
        })
        .collect())
}

fn write_mapped_programs(
    output: &mut impl Write,
    channels: &[Channel],
    pools: &[Pool],
    upstream: Option<File>,
    previous: Option<&Publication>,
) -> crate::Result<ProgramStats> {
    let mut targets_by_guide: HashMap<&str, Vec<ProgramTarget<'_>>> = HashMap::new();
    for channel in channels {
        if let Some(id) = channel.guide_id.as_deref() {
            targets_by_guide.entry(id).or_default().push(ProgramTarget {
                number: &channel.number,
                category: channel.category.as_deref(),
            });
        }
    }

    let stats = if let Some(upstream) = upstream {
        let mut input = decoded_reader(upstream, GUIDE_LIMIT)?;
        let mut planners = pools
            .iter()
            .map(|pool| Planner::new(pool, true))
            .collect::<crate::Result<Vec<_>>>()?;
        let mut stats = copy_programs(&mut input, &mut *output, &targets_by_guide, &mut planners)?;
        let mut writer = Writer::new(output);
        for planner in planners {
            let pool = planner.pool;
            let previous_slots = previous
                .map(|p| p.assignments(&pool.id))
                .unwrap_or_default();
            let mut listings = Vec::new();
            for event in events::schedule(pool, planner.candidates, &previous_slots) {
                if let (Some(xml), Some(number)) = (event.payload, event.listing.number.as_deref())
                {
                    write_program(
                        &mut writer,
                        &xml.tag,
                        &xml.content,
                        xml.version,
                        number,
                        pool.sources[event.priority].category.as_deref(),
                    )?;
                    stats.covered.insert(number.to_owned());
                    stats.total += 1;
                }
                listings.push(event.listing);
            }
            stats.schedules.insert(pool.id.clone(), listings);
        }
        if input.into_inner().limit() == 0 {
            return Err("The decoded XMLTV guide exceeds the size limit".into());
        }
        stats
    } else {
        ProgramStats::default()
    };
    Ok(stats)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleQuery {
    rules: String,
    #[serde(default)]
    guide_ids: Vec<String>,
    #[serde(default)]
    titles: Vec<String>,
}

#[derive(Serialize)]
pub struct TitleReport {
    suggestions: Vec<Title>,
    counts: Option<Vec<usize>>,
    total: usize,
    matched: usize,
}

#[derive(Serialize)]
struct Title {
    title: String,
    count: usize,
    pattern: String,
    matches: Vec<usize>,
}

pub fn pool_titles(path: &Path, query: TitleQuery) -> crate::Result<TitleReport> {
    let filter = events::compile_rules(&query.rules)?;
    let mut counts = None;
    let mut total = 0;
    let mut matched = 0;
    let mut titles = if query.guide_ids.is_empty() {
        // Recheck rules against the visible suggestions without reopening the guide.
        query.titles.into_iter().map(|title| (title, 0)).collect()
    } else {
        let mut totals = vec![0; filter.len()];
        let mut connection = catalog::open_read_only(path)?;
        let transaction = connection.transaction()?;
        let upstream = open_source_guide(&transaction, path)?;
        transaction.commit()?;
        let mut frequencies = HashMap::new();
        if let Some(file) = upstream {
            let mut input = decoded_reader(file, GUIDE_LIMIT)?;
            let guides: HashSet<_> = query.guide_ids.into_iter().collect();
            let now = events::now();
            xmltv::programmes(
                &mut input,
                |id| guides.contains(id),
                |_, tag, content, version| {
                    if let Some((_, _, title)) = timed_title(tag, content, version, now)? {
                        total += 1;
                        let matches = filter.matches(&title);
                        if matches.matched_any() {
                            matched += 1;
                        }
                        for i in matches.iter() {
                            totals[i] += 1;
                        }
                        frequencies
                            .entry(title.to_lowercase())
                            .or_insert((title, 0usize))
                            .1 += 1;
                    }
                    Ok(())
                },
            )?;
            if input.into_inner().limit() == 0 {
                return Err("The decoded XMLTV guide exceeds the size limit".into());
            }
        }
        let mut titles = frequencies.into_values().collect::<Vec<_>>();
        counts = Some(totals);
        titles.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        titles
    };
    titles.truncate(12);
    let suggestions = titles
        .into_iter()
        .map(|(title, count)| Title {
            matches: filter.matches(&title).iter().collect(),
            pattern: format!(
                "^{}$",
                regex::escape(&title)
                    .replace('\n', "\\n")
                    .replace('\r', "\\r")
            ),
            title,
            count,
        })
        .collect();
    Ok(TitleReport {
        suggestions,
        counts,
        total,
        matched,
    })
}

struct ProgrammeXml {
    tag: BytesStart<'static>,
    content: String,
    version: XmlVersion,
}

struct Planner<'a> {
    pool: &'a Pool,
    filter: regex::RegexSet,
    candidates: Vec<Candidate<Option<std::rc::Rc<ProgrammeXml>>>>,
    keep_xml: bool,
}

impl<'a> Planner<'a> {
    fn new(pool: &'a Pool, keep_xml: bool) -> crate::Result<Self> {
        Ok(Self {
            pool,
            filter: pool.settings.filter()?,
            candidates: Vec::new(),
            keep_xml,
        })
    }
}

fn timestamp(value: &str) -> Option<i64> {
    let value = value.trim();
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    let format = match digits {
        12 => "%Y%m%d%H%M %z",
        14 => "%Y%m%d%H%M%S %z",
        _ => return None,
    };
    let date = &value[..digits];
    let rest = value[digits..].trim();
    let offset = match rest {
        "" | "Z" | "z" | "UTC" | "utc" => std::borrow::Cow::Borrowed("+0000"),
        s if s.len() == 5
            && matches!(s.as_bytes()[0], b'+' | b'-')
            && s[1..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            std::borrow::Cow::Borrowed(s)
        }
        s if s.len() == 6
            && matches!(s.as_bytes()[0], b'+' | b'-')
            && s.as_bytes()[3] == b':'
            && s[1..3].bytes().all(|b| b.is_ascii_digit())
            && s[4..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            std::borrow::Cow::Owned(format!("{}{}", &s[..3], &s[4..]))
        }
        _ => return None,
    };
    jiff::Timestamp::strptime(format, format!("{date} {offset}"))
        .ok()
        .map(jiff::Timestamp::as_second)
}

fn timed_title(
    tag: &BytesStart<'_>,
    content: &str,
    version: XmlVersion,
    now: i64,
) -> crate::Result<Option<(i64, i64, String)>> {
    let time = |key| xmltv::attribute(version, tag, key).map(|s| s.as_deref().and_then(timestamp));
    let (Some(start), Some(stop)) = (time("start")?, time("stop")?) else {
        return Ok(None);
    };
    if stop <= start || stop <= now {
        return Ok(None);
    }
    let mut title = String::new();
    xmltv::match_element(content, version, "title", |text| {
        title = text.to_owned();
        !title.is_empty()
    });
    Ok((!title.is_empty()).then_some((start, stop, title)))
}

fn copy_programs<R: BufRead, W: Write>(
    input: R,
    output: W,
    targets_by_guide: &HashMap<&str, Vec<ProgramTarget<'_>>>,
    planners: &mut [Planner<'_>],
) -> crate::Result<ProgramStats> {
    let mut pool_targets = HashMap::<String, Vec<(usize, usize)>>::new();
    for (i, planner) in planners.iter().enumerate() {
        let mut seen = HashSet::new();
        for (priority, source) in planner.pool.sources.iter().enumerate() {
            if let Some(id) = &source.guide_id
                && seen.insert(id)
            {
                pool_targets
                    .entry(id.clone())
                    .or_default()
                    .push((i, priority));
            }
        }
    }
    let now = events::now();
    let mut writer = Writer::new(output);
    let mut stats = ProgramStats::default();
    stats.saw_program = xmltv::programmes(
        input,
        |id| targets_by_guide.contains_key(id) || pool_targets.contains_key(id),
        |guide_id, shared_start, content, version| {
            if let Some(sources) = pool_targets.get(guide_id)
                && let Some((start, stop, title)) =
                    timed_title(shared_start, content, version, now)?
            {
                let mut xml = None;
                for &(i, priority) in sources {
                    let planner = &mut planners[i];
                    if !planner
                        .pool
                        .settings
                        .filter_mode
                        .allows(&planner.filter, &title)
                    {
                        continue;
                    }
                    let payload = planner.keep_xml.then(|| {
                        xml.get_or_insert_with(|| {
                            std::rc::Rc::new(ProgrammeXml {
                                tag: shared_start.to_owned(),
                                content: content.to_string(),
                                version,
                            })
                        })
                        .clone()
                    });
                    planner.candidates.push(Candidate {
                        listing: Listing {
                            source: planner.pool.sources[priority].id.clone(),
                            start,
                            stop,
                            title: title.clone(),
                            number: None,
                            source_conflict: false,
                        },
                        priority,
                        payload,
                    });
                }
            }
            for target in targets_by_guide.get(guide_id).into_iter().flatten() {
                write_program(
                    &mut writer,
                    shared_start,
                    content,
                    version,
                    target.number,
                    target.category,
                )?;
                stats.covered.insert(target.number.to_owned());
                stats.total += 1;
            }
            Ok(())
        },
    )?;
    Ok(stats)
}

fn write_program(
    writer: &mut Writer<impl Write>,
    shared_start: &BytesStart<'_>,
    content: &str,
    version: XmlVersion,
    number: &str,
    category: Option<&str>,
) -> crate::Result<()> {
    let mut start = shared_start.borrow();
    start.push_attribute(("channel", number));
    writer.write_event(Event::Start(start))?;
    writer.get_mut().write_all(content.as_bytes())?;
    if let Some(category) = category
        && !xmltv::match_element(content, version, "category", |text| {
            text.eq_ignore_ascii_case(category)
        })
    {
        write!(
            writer.get_mut(),
            "<category lang=\"en\">{}</category>",
            escape(category)
        )?;
    }
    writer.write_event(Event::End(shared_start.to_end()))?;
    writeln!(writer.get_mut())?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/publishing.rs"]
mod tests;

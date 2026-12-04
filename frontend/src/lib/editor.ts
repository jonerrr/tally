export const plexCategories = ['News', 'Sports', 'Movie', 'Series', 'Kids'] as const;
export type PlexCategory = (typeof plexCategories)[number];

export type GuideStatus = 'matched' | 'missing_guide_entry' | 'no_guide_id' | 'ambiguous_name';

export type CatalogChannel = {
  id: string;
  name: string;
  category: string;
  suggested_category: PlexCategory | null;
  guide_id: string | null;
  guide_name: string | null;
  guide_ambiguous: boolean;
  has_logo: boolean;
};

export type Category = { name: string; channels: number };
export type CatalogPage = { channels: CatalogChannel[]; total: number };
export type GuideEntry = { id: string; name: string };

export type UnpublishedChannel = {
  id: string;
  number: string;
  name: string;
  provider_name: string;
  name_override: string | null;
  group: string | null;
  category: string | null;
  event_slot: boolean;
  available: boolean;
  has_logo: boolean;
  guide_id: string | null;
  guide_name: string | null;
  guide_override: string | null;
  guide_status: GuideStatus;
};

export type EditorState = {
  catalog_ready: boolean;
  refresh_available: boolean;
  unpublished: UnpublishedChannel[];
  draft: Selection;
  has_publication: boolean;
};

export type PublishedChannel = {
  id: string;
  number: string;
  name: string;
  category: string | null;
  event_slot: boolean;
  has_logo: boolean;
  guide_id: string | null;
};
export type PublishedLineup = { channels: PublishedChannel[] };

export type ScheduledEvent = { start: number; stop: number; title: string };

export type EventSchedules = {
  guide_updated_at: number | null;
  published_updated_at: number | null;
  stale: boolean;
  schedules: Record<string, ScheduledEvent | null | undefined>;
};

export type ChangedChannel = {
  channel: UnpublishedChannel;
  previous: PublishedChannel;
  fields: string[];
};

export type LineupDiff = {
  added: UnpublishedChannel[];
  changed: ChangedChannel[];
  removed: PublishedChannel[];
  hasChanges: boolean;
};

export type ChannelTestResult = {
  format: string;
  provider_status: number | null;
  first_data_ms: number;
  playback_ready_ms: number;
  streams: { codec_type: string | null; codec_name: string | null }[];
  converted_audio_tracks: number;
  audio_warning: string | null;
};

export type PublishReport = {
  channels: number;
  channels_with_programs: number;
  programs: number;
};

export type RefreshReport = {
  catalog_updated: boolean;
  guide_updated: boolean | null;
};

export const guideLabels: Record<GuideStatus, string> = {
  matched: 'Guide matched',
  missing_guide_entry: 'Guide entry missing',
  no_guide_id: 'No guide match',
  ambiguous_name: 'Multiple exact guide names'
};

export function logoUrl(id: string) {
  return `/api/images/channels/${encodeURIComponent(id)}`;
}

export function hideBrokenIcon(event: Event) {
  if (event.currentTarget instanceof HTMLImageElement) {
    event.currentTarget.hidden = true;
  }
}

export async function api<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(`/api${path}`, init);
  if (!response.ok) {
    const detail = response.headers.get('content-type')?.includes('application/json')
      ? await response.json().catch(() => null)
      : null;
    throw new Error(detail?.error ?? `Request failed (${response.status}).`);
  }
  return response.json();
}

export function jsonRequest(method: 'POST' | 'PUT', data: unknown): RequestInit {
  return {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(data)
  };
}

export function debouncedRequest<T>(
  onSuccess: (value: T) => void,
  onError: (message: string) => void,
  onDone: () => void,
  delay = 180
) {
  let pending: AbortController | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function cancel() {
    pending?.abort();
    clearTimeout(timer);
  }

  function run(path: string) {
    cancel();
    const request = new AbortController();
    pending = request;
    timer = setTimeout(() => {
      void api<T>(path, { signal: request.signal })
        .then((value) => { if (!request.signal.aborted) onSuccess(value); })
        .catch((failure) => { if (!request.signal.aborted) onError(failure instanceof Error ? failure.message : 'Request failed.'); })
        .finally(() => { if (!request.signal.aborted) onDone(); });
    }, delay);
  }

  return { run, cancel };
}

export function selection(channels: UnpublishedChannel[]) {
  return {
    channels: channels.map((row) => ({
      id: row.id,
      number: row.number.trim(),
      name: row.name_override?.trim() || null,
      category: row.category || null,
      event_slot: row.event_slot,
      guide_id: row.guide_override
    }))
  };
}

export type Selection = ReturnType<typeof selection>;

export function displayName(row: UnpublishedChannel) {
  return row.name_override?.trim() || row.provider_name;
}

export function publication(channels: UnpublishedChannel[]): PublishedLineup {
  return {
    channels: channels.map(({ id, number, category, event_slot, has_logo, guide_id, name }) => ({
      id, number, category, event_slot, has_logo, guide_id, name
    }))
  };
}

export function channelChanges(row: UnpublishedChannel, previous: PublishedChannel) {
  const fields: string[] = [];
  if (previous.number !== row.number.trim()) fields.push('Number');
  if (previous.name !== displayName(row)) fields.push('Name');
  if (previous.category !== (row.category || null)) fields.push('Category');
  if (previous.event_slot !== row.event_slot) fields.push('Event slot');
  if (previous.guide_id !== row.guide_id) fields.push('Guide');
  if (previous.has_logo !== row.has_logo) fields.push('Logo');
  return fields;
}

const channelOrder = new Intl.Collator('en', { numeric: true });
export function sortedChannels<T extends { number: string }>(channels: T[]) {
  return channels.toSorted((a, b) => channelOrder.compare(a.number, b.number));
}

export function computeDiff(
  unpublished: UnpublishedChannel[],
  published: PublishedLineup | null
): LineupDiff {
  const ordered = sortedChannels(unpublished);
  if (!published) {
    return {
      added: ordered,
      changed: [],
      removed: [],
      hasChanges: ordered.length > 0
    };
  }
  const previousMap = new Map(published.channels.map((row) => [row.id, row]));
  const added: UnpublishedChannel[] = [];
  const changed: ChangedChannel[] = [];
  for (const channel of ordered) {
    const previous = previousMap.get(channel.id);
    if (!previous) {
      added.push(channel);
      continue;
    }
    previousMap.delete(channel.id);
    const fields = channelChanges(channel, previous);
    if (fields.length > 0) {
      changed.push({ channel, previous, fields });
    }
  }
  const removed = sortedChannels([...previousMap.values()]);
  return {
    added,
    changed,
    removed,
    hasChanges: added.length > 0 || changed.length > 0 || removed.length > 0
  };
}

export function nextNumber(channels: UnpublishedChannel[]) {
  let maximum = 0n;
  for (const { number } of channels) {
    const major = number.trim().split('.')[0];
    if (/^\d+$/.test(major)) {
      const value = BigInt(major);
      if (value > maximum) maximum = value;
    }
  }
  return maximum + 1n;
}

export function channelNumberKey(number: string) {
  const trimmed = number.trim();
  const dot = trimmed.indexOf('.');
  const major = dot < 0 ? trimmed : trimmed.slice(0, dot);
  const minor = dot < 0 ? '0' : trimmed.slice(dot + 1);
  return `${major.replace(/^0+/, '')}.${minor.replace(/^0+/, '')}`;
}

const eventSlotPattern = /^\s*([^:]+?\d{1,3})\s*:\s*(.*)$/u;

export function eventSlotName(row: UnpublishedChannel) {
  return (
    row.provider_name.match(eventSlotPattern)?.[1].trim()
    || row.provider_name.trim()
    || `Event slot ${row.number}`
  );
}

const eventTime = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

export function formatEventTime(seconds: number) {
  return eventTime.format(seconds * 1000);
}

type EventChannel = { guide_id: string | null; guide_status?: GuideStatus };

export function eventScheduleLabel(row: EventChannel, data: EventSchedules | null, loading = false) {
  if (row.guide_status && row.guide_status !== 'matched') return guideLabels[row.guide_status];
  if (!row.guide_id) return 'Guide unmapped';
  if (data === null) return loading ? 'Loading schedule…' : 'Guide schedule unavailable';
  if (data.guide_updated_at == null) return 'Guide schedule unavailable';
  if (!Object.hasOwn(data.schedules, row.guide_id)) return loading ? 'Loading schedule…' : 'Guide entry missing';
  const event = data.schedules[row.guide_id];
  const now = Date.now() / 1000;
  if (!event || event.stop <= now) return data.stale ? 'No event listed in the last guide' : 'No event listed';
  const state = event.start <= now ? 'Scheduled now' : 'Upcoming';
  return `${state} · ${event.title} · ${formatEventTime(event.start)}${data.stale ? ' · stale guide' : ''}`;
}

export function catalogAnnouncement(row: UnpublishedChannel, data: EventSchedules | null) {
  const title = row.provider_name.match(eventSlotPattern)?.[2].trim();
  if (!title) return null;
  const normalized = title.replace(/\s+/g, ' ').replace(/[.!:]+$/u, '').trimEnd();
  if (
    /^(?:no (?:scheduled )?(?:event|game|match)|no (?:event|game|match) today|signing off)$/i.test(normalized)
    || /^live in \d+\s*(?:days?|hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)(?:[^a-z]|$)/i.test(normalized)
  ) {
    return null;
  }
  const scheduled = row.guide_id && Object.hasOwn(data?.schedules ?? {}, row.guide_id)
    ? data?.schedules[row.guide_id]?.title : null;
  return scheduled && title.toLowerCase().includes(scheduled.toLowerCase()) ? null : title;
}

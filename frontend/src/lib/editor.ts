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

export type GuideEntry = { id: string; name: string };

export type UnpublishedEntry = {
  id: string;
  number: string;
  name: string;
  provider_name: string;
  name_override: string | null;
  category: string | null;
  available: boolean;
  has_logo: boolean;
  guide_id: string | null;
  guide_name: string | null;
  guide_override: string | null;
  guide_status: GuideStatus;
};

export type PoolSettings = { slots: number; exclusions: string };
export type EventListing = {
  source_conflict: boolean;
  title: string;
  source: string;
  start: number;
  stop: number;
  number: string | null;
};

export type UnpublishedGroup = {
  pool?: PoolSettings | null;
  inactivePool?: PoolSettings;
  id: string;
  name: string;
  start_number: number;
  entries: UnpublishedEntry[];
};

export type InspectorTarget =
  | { kind: 'entry'; id: string }
  | { kind: 'group'; id: string }
  | null;

export type EditorState = {
  tuner_url: string;
  catalog_ready: boolean;
  refresh_available: boolean;
  unpublished: UnpublishedGroup[];
  draft: Selection;
  has_publication: boolean;
};

export type PublishedChannel = {
  pool_id?: string;
  id: string;
  number: string;
  name: string;
  category: string | null;
  has_logo: boolean;
  guide_id: string | null;
};
type PublishedPool = {
  id: string;
  start_number: number;
  settings: PoolSettings;
  sources: Pick<PublishedChannel, 'id' | 'guide_id' | 'category'>[];
};
export type PublishedLineup = { channels: PublishedChannel[]; pools?: PublishedPool[] };

export type ChangedChannel = {
  channel: PublishedChannel;
  previous: PublishedChannel;
  fields: string[];
};

export type PublishPreview = {
  groups: UnpublishedGroup[];
  lineup: PublishedLineup;
  guide_revision: string | null;
  schedules: Record<string, EventListing[]>;
};

export type LineupDiff = {
  pools: { id: string; name: string; changes: string[] }[];
  added: PublishedChannel[];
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

export function newId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, '0'));
  return `${hex.slice(0, 4).join('')}-${hex.slice(4, 6).join('')}-${hex.slice(6, 8).join('')}-${hex.slice(8, 10).join('')}-${hex.slice(10).join('')}`;
}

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

export function entryNumber(group: Pick<UnpublishedGroup, 'start_number' | 'pool'>, index: number): string {
  if (!Number.isInteger(group.start_number) || group.start_number < 1) return '—';
  return group.pool ? `#${index + 1}` : String(group.start_number + index);
}

export function groupSize(group: UnpublishedGroup) {
  return group.pool?.slots ?? group.entries.length;
}

function groupEnd(group: UnpublishedGroup) {
  return Math.max(1, group.start_number || 1) + Math.max(0, groupSize(group) - 1);
}

export function groupRangeLabel(group: UnpublishedGroup): string {
  if (!Number.isInteger(group.start_number) || group.start_number < 1) return 'Invalid';
  const size = groupSize(group);
  if (!size) return `Starts at ${group.start_number}`;
  if (size === 1) return String(group.start_number);
  return `${group.start_number}–${groupEnd(group)}`;
}

export function showModal(node: HTMLDialogElement) {
  node.showModal();
}

// Keep inactive settings local to the draft. Selection only sends the active mode.
export function updateGroup(group: UnpublishedGroup, changes: Partial<Pick<UnpublishedGroup, 'name' | 'start_number' | 'pool'>>) {
  const next = { ...group, ...changes };
  if (group.pool && !next.pool) next.inactivePool = group.pool;
  return changes.start_number !== undefined || !!group.pool !== !!next.pool ? renumberGroup(next) : next;
}

export function renumberGroup(group: UnpublishedGroup): UnpublishedGroup {
  return {
    ...group,
    entries: group.entries.map((entry, index) => ({
      ...entry,
      number: entryNumber(group, index)
    }))
  };
}

export function sortedGroups(groups: UnpublishedGroup[]): UnpublishedGroup[] {
  return groups
    .toSorted((a, b) => a.start_number - b.start_number)
    .map(renumberGroup);
}

export function normalizeSearch(value: string): string {
  return value.trim().replace(/\s+/g, ' ').toLowerCase();
}

export type GroupValidationIssues = {
  overlappingIds: Set<string>;
  blankNameIds: Set<string>;
  messagesByGroup: Map<string, string>;
  summary: string | null;
};

export function groupValidationIssues(groups: UnpublishedGroup[]): GroupValidationIssues {
  const overlappingIds = new Set<string>();
  const blankNameIds = new Set<string>();
  const messagesByGroup = new Map<string, string>();
  let summary: string | null = null;

  const setMessage = (groupId: string, msg: string) => {
    if (!messagesByGroup.has(groupId)) {
      messagesByGroup.set(groupId, msg);
    }
    if (summary === null) {
      summary = msg;
    }
  };

  const valid: UnpublishedGroup[] = [];
  for (const group of groups) {
    if (!group.name.trim()) {
      blankNameIds.add(group.id);
      setMessage(group.id, `Group starting at ${group.start_number} needs a name.`);
    }
    if (!Number.isInteger(group.start_number) || group.start_number < 1) {
      overlappingIds.add(group.id);
      setMessage(
        group.id,
        `Group "${group.name.trim() || 'Untitled'}" must start at channel 1 or higher.`
      );
    } else {
      valid.push(group);
    }
  }

  valid.sort((a, b) => a.start_number - b.start_number);
  for (let i = 0; i < valid.length - 1; i += 1) {
    const prev = valid[i];
    const next = valid[i + 1];
    const prevName = prev.name.trim() || 'Untitled';
    const nextName = next.name.trim() || 'Untitled';
    const prevEnd = groupEnd(prev);
    if (prev.start_number === next.start_number) {
      overlappingIds.add(prev.id);
      overlappingIds.add(next.id);
      const msg = `Groups "${prevName}" and "${nextName}" both start at channel ${prev.start_number}.`;
      setMessage(prev.id, msg);
      setMessage(next.id, msg);
    } else if (prevEnd >= next.start_number) {
      overlappingIds.add(prev.id);
      overlappingIds.add(next.id);
      const msg = `Group "${prevName}" (${prev.start_number}–${prevEnd}) overlaps "${nextName}" (starts at ${next.start_number}).`;
      setMessage(prev.id, msg);
      setMessage(next.id, msg);
    }
  }

  return { overlappingIds, blankNameIds, messagesByGroup, summary };
}

export function resolveGroupOverlaps(groups: UnpublishedGroup[]): UnpublishedGroup[] {
  const ordered = groups
    .map((group) => ({
      ...group,
      start_number:
        Number.isInteger(group.start_number) && group.start_number >= 1 ? group.start_number : 1
    }))
    .toSorted((a, b) => a.start_number - b.start_number);

  return assignStarts(ordered, ordered.map((group) => group.start_number));
}

function assignStarts(ordered: UnpublishedGroup[], slots: number[]) {
  const reassigned: UnpublishedGroup[] = [];
  for (let i = 0; i < ordered.length; i += 1) {
    let start = slots[i];
    if (i > 0) {
      const prev = reassigned[i - 1];
      const prevEnd = groupEnd(prev);
      if (start <= prevEnd) {
        start = start % 100 === 0 ? (Math.floor(prevEnd / 100) + 1) * 100 : prevEnd + 1;
      }
    }
    reassigned.push(renumberGroup({ ...ordered[i], start_number: start }));
  }
  return reassigned;
}

export function nextGroupStartNumber(groups: UnpublishedGroup[]): number {
  if (groups.length === 0) return 100;
  let maxUsed = 0;
  for (const group of groups) {
    maxUsed = Math.max(maxUsed, groupEnd(group));
  }
  return (Math.floor(maxUsed / 100) + 1) * 100;
}

export function reorderGroups(
  groups: UnpublishedGroup[],
  groupId: string,
  targetIndex: number
): UnpublishedGroup[] {
  const ordered = sortedGroups(groups);
  const fromIndex = ordered.findIndex((group) => group.id === groupId);
  if (fromIndex < 0) return groups;

  const slots = ordered.map((group) =>
    Number.isInteger(group.start_number) && group.start_number >= 1 ? group.start_number : 1
  );
  const insertAt = Math.max(
    0,
    Math.min(ordered.length - 1, targetIndex > fromIndex ? targetIndex - 1 : targetIndex)
  );
  if (insertAt === fromIndex) return groups;
  const [moving] = ordered.splice(fromIndex, 1);
  ordered.splice(insertAt, 0, moving);

  return assignStarts(ordered, slots);
}

export function moveEntries(
  groups: UnpublishedGroup[],
  entryIds: string[],
  targetGroupId: string,
  targetIndex: number
): UnpublishedGroup[] {
  const movingSet = new Set(entryIds);
  if (movingSet.size === 0) return groups;
  const targetGroup = groups.find((group) => group.id === targetGroupId);
  if (!targetGroup) return groups;

  const clampedTargetIndex = Math.max(0, Math.min(targetGroup.entries.length, targetIndex));
  let removedBefore = 0;
  for (let i = 0; i < clampedTargetIndex; i += 1) {
    if (movingSet.has(targetGroup.entries[i].id)) removedBefore += 1;
  }
  const adjustedIndex = clampedTargetIndex - removedBefore;

  const movingEntries: UnpublishedEntry[] = [];
  for (const group of groups) {
    for (const entry of group.entries) {
      if (movingSet.has(entry.id)) movingEntries.push(entry);
    }
  }
  if (movingEntries.length === 0) return groups;

  return groups.map((group) => {
    const remaining = group.entries.filter((entry) => !movingSet.has(entry.id));
    if (group.id === targetGroupId) {
      const nextEntries = [...remaining];
      nextEntries.splice(adjustedIndex, 0, ...movingEntries);
      return renumberGroup({ ...group, entries: nextEntries });
    }
    return renumberGroup({ ...group, entries: remaining });
  });
}

export function canNudgeEntries(
  groups: UnpublishedGroup[],
  entryIds: string[],
  delta: -1 | 1
): boolean {
  const moving = new Set(entryIds);
  if (moving.size === 0) return false;

  for (const group of groups) {
    const entries = group.entries;
    if (delta === -1) {
      for (let i = 1; i < entries.length; i += 1) {
        if (moving.has(entries[i].id) && !moving.has(entries[i - 1].id)) {
          return true;
        }
      }
    } else {
      for (let i = entries.length - 2; i >= 0; i -= 1) {
        if (moving.has(entries[i].id) && !moving.has(entries[i + 1].id)) {
          return true;
        }
      }
    }
  }
  return false;
}

export function nudgeEntries(
  groups: UnpublishedGroup[],
  entryIds: string[],
  delta: -1 | 1
): UnpublishedGroup[] {
  const moving = new Set(entryIds);
  if (moving.size === 0) return groups;

  return groups.map((group) => {
    const next = [...group.entries];
    let changed = false;
    if (delta === -1) {
      for (let i = 1; i < next.length; i += 1) {
        if (moving.has(next[i].id) && !moving.has(next[i - 1].id)) {
          [next[i - 1], next[i]] = [next[i], next[i - 1]];
          changed = true;
        }
      }
    } else {
      for (let i = next.length - 2; i >= 0; i -= 1) {
        if (moving.has(next[i].id) && !moving.has(next[i + 1].id)) {
          [next[i], next[i + 1]] = [next[i + 1], next[i]];
          changed = true;
        }
      }
    }
    return changed ? renumberGroup({ ...group, entries: next }) : group;
  });
}

export function selection(groups: UnpublishedGroup[]) {
  return {
    groups: sortedGroups(groups).map((group) => ({
      id: group.id,
      name: group.name.trim(),
      start_number: group.start_number,
      pool: group.pool ?? null,
      entries: group.entries.map((row) => ({
        id: row.id,
        name: row.name_override?.trim() || null,
        category: row.category || null,
        guide_id: row.guide_override
      }))
    }))
  };
}

export type Selection = ReturnType<typeof selection>;

export function displayName(row: Pick<UnpublishedEntry, 'name_override' | 'provider_name'>) {
  return row.name_override?.trim() || row.provider_name;
}

export function channelChanges(row: UnpublishedEntry | PublishedChannel, previous: PublishedChannel) {
  const fields: string[] = [];
  if (previous.number !== row.number) fields.push('Number');
  if (previous.name !== ('provider_name' in row ? displayName(row) : row.name)) fields.push('Name');
  if (previous.category !== (row.category || null)) fields.push('Category');
  if (previous.guide_id !== row.guide_id) fields.push('Guide');
  if (previous.has_logo !== row.has_logo) fields.push('Logo');
  return fields;
}

const channelOrder = new Intl.Collator('en', { numeric: true });

export function sourceWarnings(group: UnpublishedGroup) {
  const seen = new Set<string>();
  const warnings = new Map<string, string>();
  for (const entry of group.entries) {
    if (entry.guide_id && seen.has(entry.guide_id)) warnings.set(entry.id, 'Duplicate · ignored');
    else if (entry.guide_status === 'missing_guide_entry') warnings.set(entry.id, 'Unmatched');
    else if (entry.guide_status === 'ambiguous_name') warnings.set(entry.id, 'Ambiguous');
    else if (!entry.guide_id) warnings.set(entry.id, 'No guide');
    if (entry.guide_id) seen.add(entry.guide_id);
  }
  return warnings;
}

export function sourceWarningDetail(group: UnpublishedGroup, entryId: string): string | null {
  if (!group.pool) return null;
  const seen = new Map<string, { index: number; entry: UnpublishedEntry }>();
  for (let index = 0; index < group.entries.length; index += 1) {
    const entry = group.entries[index];
    const owner = entry.guide_id ? seen.get(entry.guide_id) : undefined;
    if (entry.id === entryId) {
      if (owner) {
        return `Duplicate guide ID: #${owner.index + 1} (${displayName(owner.entry)}) already uses this guide, so this source will be ignored.`;
      }
      if (entry.guide_status === 'missing_guide_entry') {
        return 'The selected guide ID is missing from the imported XMLTV guide.';
      }
      if (entry.guide_status === 'ambiguous_name') {
        return 'Multiple XMLTV guide entries share this channel name. Pick a specific guide entry below.';
      }
      if (!entry.guide_id) {
        return 'No XMLTV guide is matched to this source, so its events cannot be scheduled.';
      }
      return null;
    }
    if (entry.guide_id && !owner) {
      seen.set(entry.guide_id, { index, entry });
    }
  }
  return null;
}

function poolChanges(groups: UnpublishedGroup[], published: PublishedLineup | null) {
  const previous = new Map(published?.pools?.map((pool) => [pool.id, pool]));
  return groups.flatMap(({ id, name, pool, entries }) => {
    const old = previous.get(id);
    if (!pool || !old) return [];
    const changes: string[] = [];
    if (old.settings.exclusions !== pool.exclusions) changes.push('Exclusions changed');
    const sources = new Map(old.sources.map((source) => [source.id, source]));
    const common = entries.filter((entry) => sources.has(entry.id));
    const added = entries.length - common.length;
    const removed = old.sources.length - common.length;
    if (added) changes.push(`${added} ${added === 1 ? 'source' : 'sources'} added`);
    if (removed) changes.push(`${removed} ${removed === 1 ? 'source' : 'sources'} removed`);
    const ids = new Set(common.map((entry) => entry.id));
    if (old.sources.filter((row) => ids.has(row.id)).some((row, i) => row.id !== common[i].id)) {
      changes.push('Source priority changed');
    }
    if (common.some((row) => sources.get(row.id)?.guide_id !== row.guide_id)) changes.push('Guide mappings changed');
    if (common.some((row) => (sources.get(row.id)?.category ?? null) !== (row.category || null))) {
      changes.push('Categories changed');
    }
    return changes.length ? [{ id, name, changes }] : [];
  });
}

// The toolbar only counts edits. Rust constructs virtual channels and their IDs for review.
export function draftSummary(groups: UnpublishedGroup[], published: PublishedLineup | null) {
  const rows = new Map(published?.channels.map((row) => [row.id, row]));
  const slots = Object.groupBy(published?.channels.filter((row) => row.pool_id) ?? [], (row) => row.pool_id!);
  const selected = new Set<string>();
  let added = 0;
  let changed = poolChanges(groups, published).length;
  for (const group of groups) {
    if (group.pool) {
      const old = slots[group.id] ?? [];
      added += Math.max(0, group.pool.slots - old.length);
      old.slice(0, group.pool.slots).forEach((row, index) => {
        rows.delete(row.id);
        if (row.number !== String(group.start_number + index) || row.name !== `${group.name.trim()} ${index + 1}`) changed++;
      });
    }
    for (const entry of group.entries) {
      selected.add(entry.id);
      if (group.pool) continue;
      const old = rows.get(entry.id);
      if (!old) added++;
      else if (channelChanges(entry, old).length) changed++;
      rows.delete(entry.id);
    }
  }
  const restorable = [...rows.values()].filter((row) => !row.pool_id && !selected.has(row.id))
    .sort((a, b) => channelOrder.compare(a.number, b.number));
  return { added, changed, removed: rows.size, restorable, hasChanges: added + changed + rows.size > 0 };
}

export function computeDiff(preview: PublishPreview, published: PublishedLineup | null): LineupDiff {
  const previousMap = new Map(published?.channels.map((row) => [row.id, row]));
  const pools = poolChanges(preview.groups, published);
  const added: PublishedChannel[] = [];
  const changed: ChangedChannel[] = [];
  for (const channel of preview.lineup.channels) {
    const previous = previousMap.get(channel.id);
    if (!previous) added.push(channel);
    else {
      const fields = channelChanges(channel, previous);
      if (fields.length) changed.push({ channel, previous, fields });
      previousMap.delete(channel.id);
    }
  }
  const removed = [...previousMap.values()];
  return { pools, added, changed, removed, hasChanges: added.length + changed.length + removed.length + pools.length > 0 };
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

// Count distinct feeds at each boundary. Stops precede starts for adjacent events.
export function peakSlots(events: EventListing[]) {
  const points = events.flatMap((row) => [
    { time: row.start, source: row.source, delta: 1 },
    { time: row.stop, source: row.source, delta: -1 }
  ]).sort((a, b) => a.time - b.time || a.delta - b.delta);
  const active = new Map<string, number>();
  let peak = 0;
  for (const { source, delta } of points) {
    const count = (active.get(source) ?? 0) + delta;
    if (count) active.set(source, count);
    else active.delete(source);
    peak = Math.max(peak, active.size);
  }
  return peak;
}

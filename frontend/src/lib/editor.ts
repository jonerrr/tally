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

export type UnpublishedGroup = {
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
  id: string;
  number: string;
  name: string;
  category: string | null;
  has_logo: boolean;
  guide_id: string | null;
};
export type PublishedLineup = { channels: PublishedChannel[] };

export type ChangedChannel = {
  channel: UnpublishedEntry;
  previous: PublishedChannel;
  fields: string[];
};

export type LineupDiff = {
  added: UnpublishedEntry[];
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

export function entryNumber(group: Pick<UnpublishedGroup, 'start_number'>, index: number): string {
  if (!Number.isInteger(group.start_number) || group.start_number < 1) return '—';
  return String(group.start_number + index);
}

export function groupRangeLabel(group: Pick<UnpublishedGroup, 'start_number' | 'entries'>): string {
  if (!Number.isInteger(group.start_number) || group.start_number < 1) return 'Invalid';
  if (group.entries.length === 0) return `Starts at ${group.start_number}`;
  if (group.entries.length === 1) return String(group.start_number);
  return `${group.start_number}–${group.start_number + group.entries.length - 1}`;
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
    const prevEnd = prev.start_number + Math.max(0, prev.entries.length - 1);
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

  const reassigned: UnpublishedGroup[] = [];
  for (let i = 0; i < ordered.length; i += 1) {
    let start = ordered[i].start_number;
    if (i > 0) {
      const prev = reassigned[i - 1];
      const prevEnd = prev.start_number + Math.max(0, prev.entries.length - 1);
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
    const start = Number.isInteger(group.start_number) && group.start_number >= 1 ? group.start_number : 1;
    const end = start + Math.max(0, group.entries.length - 1);
    if (end > maxUsed) maxUsed = end;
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

  const reassigned: UnpublishedGroup[] = [];
  for (let i = 0; i < ordered.length; i += 1) {
    let start = slots[i];
    if (i > 0) {
      const prev = reassigned[i - 1];
      const prevEnd = prev.start_number + Math.max(0, prev.entries.length - 1);
      if (start <= prevEnd) {
        start = start % 100 === 0 ? (Math.floor(prevEnd / 100) + 1) * 100 : prevEnd + 1;
      }
    }
    reassigned.push(renumberGroup({ ...ordered[i], start_number: start }));
  }
  return reassigned;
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

export function publication(groups: UnpublishedGroup[]): PublishedLineup {
  const channels: PublishedChannel[] = [];
  for (const group of sortedGroups(groups)) {
    group.entries.forEach((entry, index) => {
      channels.push({
        id: entry.id,
        number: entryNumber(group, index),
        name: displayName(entry),
        category: entry.category || null,
        has_logo: entry.has_logo,
        guide_id: entry.guide_id
      });
    });
  }
  return { channels };
}

export function channelChanges(row: UnpublishedEntry, previous: PublishedChannel) {
  const fields: string[] = [];
  if (previous.number !== row.number) fields.push('Number');
  if (previous.name !== displayName(row)) fields.push('Name');
  if (previous.category !== (row.category || null)) fields.push('Category');
  if (previous.guide_id !== row.guide_id) fields.push('Guide');
  if (previous.has_logo !== row.has_logo) fields.push('Logo');
  return fields;
}

const channelOrder = new Intl.Collator('en', { numeric: true });

export function computeDiff(
  groups: UnpublishedGroup[],
  published: PublishedLineup | null
): LineupDiff {
  const ordered = sortedGroups(groups).flatMap((group) => group.entries);
  if (!published) {
    return {
      added: ordered,
      changed: [],
      removed: [],
      hasChanges: ordered.length > 0
    };
  }
  const previousMap = new Map(published.channels.map((row) => [row.id, row]));
  const added: UnpublishedEntry[] = [];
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
  const removed = [...previousMap.values()].toSorted((a, b) =>
    channelOrder.compare(a.number, b.number)
  );
  return {
    added,
    changed,
    removed,
    hasChanges: added.length > 0 || changed.length > 0 || removed.length > 0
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

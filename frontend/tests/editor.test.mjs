import test from 'node:test';
import assert from 'node:assert/strict';
import {
  computeDiff, draftSummary, groupRangeLabel, peakSlots, resolveGroupOverlaps,
  selection, sourceWarningDetail, sourceWarnings, updateGroup
} from '../src/lib/editor.ts';

const entries = ['A', 'B', 'C'].map((name, index) => ({
  id: name, name, provider_name: name, number: String(900 + index),
  category: null, guide_id: name, guide_status: 'matched', has_logo: false
}));
const group = { id: 'sports', name: 'Hockey', entries, start_number: 900 };
const pool = { slots: 2, exclusions: '^Idle$' };
const sports = updateGroup(group, { pool });
const channels = [0, 1].map((index) => ({
  id: `stable-${index}`, pool_id: group.id, name: `Hockey ${index + 1}`,
  number: String(900 + index), category: null, has_logo: false, guide_id: null
}));
const published = { channels, pools: [{ id: group.id, settings: pool, sources: entries, start_number: 900 }] };

test('a converted source is removed from Plex but cannot be selected for restore', () => {
  const old = { channels: entries };
  const summary = draftSummary([sports], old);
  assert.equal(summary.removed, 3);
  assert.equal(summary.added, 2);
  assert.deepEqual(summary.restorable, []);
  assert.equal(computeDiff({ groups: [sports], lineup: published, schedules: {} }, old).removed.length, 3);
  const partial = { ...sports, entries: sports.entries.slice(1) };
  assert.deepEqual(draftSummary([partial], old).restorable.map((row) => row.id), ['A']);
});

test('switching modes keeps inactive rules out of the request and restores settings explicitly', () => {
  const individual = updateGroup(sports, { pool: null });
  const saved = selection([individual]).groups[0];
  assert.equal(saved.pool, null);
  assert.ok(!('inactivePool' in saved));
  const restored = updateGroup(individual, { pool: individual.inactivePool });
  assert.deepEqual(restored.pool, pool);
  assert.equal(restored.entries[0].number, '#1');
  assert.equal(groupRangeLabel(restored), '900–901');
  assert.equal(resolveGroupOverlaps([restored, { ...group, id: 'next', start_number: 901 }])[1].start_number, 902);
  const explicit = updateGroup(individual, { pool: { slots: 4, exclusions: '' } });
  assert.deepEqual(explicit.pool, { slots: 4, exclusions: '' });
});

test('slot count changes are not double-counted alongside added or removed channels', () => {
  const expanded = updateGroup(sports, { pool: { ...pool, slots: 3 } });
  const summary = draftSummary([expanded], published);
  assert.equal(summary.added, 1);
  assert.equal(summary.changed, 0);
  const expandedLineup = {
    ...published,
    channels: [
      ...channels,
      { id: 'stable-2', pool_id: group.id, name: 'Hockey 3', number: '902', category: null, has_logo: false, guide_id: null }
    ]
  };
  const diff = computeDiff({ groups: [expanded], lineup: expandedLineup, schedules: {} }, published);
  assert.equal(diff.added.length, 1);
  assert.equal(diff.pools.length, 0);
});

test('source order and exclusions appear once per pool, independent of slot count', () => {
  assert.equal(draftSummary([sports], published).hasChanges, false);
  const changed = { ...sports, entries: sports.entries.toReversed(), pool: { ...pool, exclusions: '' } };
  const diff = computeDiff({ groups: [changed], lineup: published, schedules: {} }, published);
  assert.deepEqual(diff.pools[0].changes, ['Exclusions changed', 'Source priority changed']);
  assert.equal(diff.changed.length, 0);
  assert.equal(draftSummary([changed], published).changed, 1);
});

test('mapping diagnostics distinguish duplicate and missing guides', () => {
  const rows = [entries[0], { ...entries[1], guide_id: 'A' }, { ...entries[2], guide_status: 'missing_guide_entry' }];
  const withWarnings = { ...sports, entries: rows };
  assert.deepEqual([...sourceWarnings(withWarnings)], [['B', 'Duplicate · ignored'], ['C', 'Unmatched']]);
  assert.match(sourceWarningDetail(withWarnings, 'B') ?? '', /#1 \(A\)/);
  assert.equal(sourceWarningDetail(withWarnings, 'A'), null);
});

test('peak capacity handles adjacent events, duplicate feeds and large guides', () => {
  const events = Array.from({ length: 20000 }, (_, i) => ({ start: i, stop: i + 1, source: String(i % 3) }));
  assert.equal(peakSlots(events), 1);
  assert.equal(peakSlots([...events, ...events, { start: 0, stop: 20, source: 'other' }]), 2);
});

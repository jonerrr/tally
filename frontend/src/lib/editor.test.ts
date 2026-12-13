import { describe, expect, test } from 'vitest';
import {
	computeDiff,
	draftSummary,
	groupRangeLabel,
	peakSlots,
	resolveGroupOverlaps,
	selection,
	sourceWarningDetail,
	sourceWarnings,
	updateGroup,
	type EventListing,
	type PoolSettings,
	type PublishedChannel,
	type PublishedLineup,
	type UnpublishedEntry,
	type UnpublishedGroup
} from './editor';

function makeEntry(name: string, index: number): UnpublishedEntry {
	return {
		id: name,
		name,
		provider_name: name,
		name_override: null,
		number: String(900 + index),
		category: null,
		available: true,
		has_logo: false,
		guide_id: name,
		guide_name: name,
		guide_override: null,
		guide_status: 'matched'
	};
}

const entries = ['A', 'B', 'C'].map(makeEntry);
const group: UnpublishedGroup = { id: 'sports', name: 'Hockey', entries, start_number: 900 };
const pool: PoolSettings = {
	slots: 2,
	filter_mode: 'exclude',
	deduplicate: false,
	rules: '^Idle$'
};
const sports = updateGroup(group, { pool });
const channels: PublishedChannel[] = [0, 1].map((index) => ({
	id: `stable-${index}`,
	pool_id: group.id,
	name: `Hockey ${index + 1}`,
	number: String(900 + index),
	category: null,
	has_logo: false,
	guide_id: null
}));
const published: PublishedLineup = {
	channels,
	pools: [{ id: group.id, settings: pool, sources: entries, start_number: 900 }]
};

describe('editor helpers', () => {
	test('a converted source is removed from Plex but cannot be selected for restore', () => {
		const old: PublishedLineup = { channels: entries };
		const summary = draftSummary([sports], old);
		expect(summary.removed).toBe(3);
		expect(summary.added).toBe(2);
		expect(summary.restorable).toEqual([]);
		expect(
			computeDiff({ groups: [sports], lineup: published, guide_revision: null, schedules: {} }, old)
				.removed.length
		).toBe(3);
		const partial = { ...sports, entries: sports.entries.slice(1) };
		expect(draftSummary([partial], old).restorable.map((row) => row.id)).toEqual(['A']);
	});

	test('switching modes keeps inactive rules out of the request and restores settings explicitly', () => {
		const individual = updateGroup(sports, { pool: null });
		const saved = selection([individual]).groups[0];
		expect(saved.pool).toBeNull();
		expect('inactivePool' in saved).toBe(false);

		const restored = updateGroup(individual, { pool: individual.inactivePool });
		expect(restored.pool).toEqual(pool);
		expect(restored.entries[0].number).toBe('#1');
		expect(groupRangeLabel(restored)).toBe('900–901');
		expect(
			resolveGroupOverlaps([restored, { ...group, id: 'next', start_number: 901 }])[1].start_number
		).toBe(902);

		const explicit = updateGroup(individual, {
			pool: { slots: 4, filter_mode: 'exclude', deduplicate: false, rules: '' }
		});
		expect(explicit.pool).toEqual({
			slots: 4,
			filter_mode: 'exclude',
			deduplicate: false,
			rules: ''
		});
	});

	test('slot count changes are not double-counted alongside added or removed channels', () => {
		const expanded = updateGroup(sports, { pool: { ...pool, slots: 3 } });
		const summary = draftSummary([expanded], published);
		expect(summary.added).toBe(1);
		expect(summary.changed).toBe(0);

		const expandedLineup: PublishedLineup = {
			...published,
			channels: [
				...channels,
				{
					id: 'stable-2',
					pool_id: group.id,
					name: 'Hockey 3',
					number: '902',
					category: null,
					has_logo: false,
					guide_id: null
				}
			]
		};
		const diff = computeDiff(
			{ groups: [expanded], lineup: expandedLineup, guide_revision: null, schedules: {} },
			published
		);
		expect(diff.added.length).toBe(1);
		expect(diff.pools.length).toBe(0);
	});

	test('changing only the title filter mode needs publication', () => {
		const changed = updateGroup(sports, { pool: { ...pool, filter_mode: 'include' } });
		expect(draftSummary([changed], published).changed).toBe(1);
	});

	test('changing only duplicate handling appears in publish review', () => {
		const changed = updateGroup(sports, { pool: { ...pool, deduplicate: true } });
		const diff = computeDiff(
			{ groups: [changed], lineup: published, guide_revision: null, schedules: {} },
			published
		);
		expect(diff.pools[0].changes).toEqual(['Duplicate events merged']);
		expect(draftSummary([changed], published).changed).toBe(1);
	});

	test('source order and rules appear once per pool, independent of slot count', () => {
		expect(draftSummary([sports], published).hasChanges).toBe(false);
		const changed = {
			...sports,
			entries: sports.entries.toReversed(),
			pool: { ...pool, rules: '' }
		};
		const diff = computeDiff(
			{ groups: [changed], lineup: published, guide_revision: null, schedules: {} },
			published
		);
		expect(diff.pools[0].changes).toEqual(['Title filter changed', 'Source priority changed']);
		expect(diff.changed.length).toBe(0);
		expect(draftSummary([changed], published).changed).toBe(1);
	});

	test('mapping diagnostics distinguish duplicate and missing guides', () => {
		const rows: UnpublishedEntry[] = [
			entries[0],
			{ ...entries[1], guide_id: 'A' },
			{ ...entries[2], guide_status: 'missing_guide_entry' }
		];
		const withWarnings = { ...sports, entries: rows };
		expect([...sourceWarnings(withWarnings)]).toEqual([
			['B', 'Duplicate · ignored'],
			['C', 'Unmatched']
		]);
		expect(sourceWarningDetail(withWarnings, 'B') ?? '').toMatch(/#1 \(A\)/);
		expect(sourceWarningDetail(withWarnings, 'A')).toBeNull();
	});

	test('peak capacity handles adjacent events, duplicate feeds and large guides', () => {
		const events: EventListing[] = Array.from({ length: 20000 }, (_, i) => ({
			title: `Event ${i}`,
			source_conflict: false,
			number: null,
			start: i,
			stop: i + 1,
			source: String(i % 3)
		}));
		expect(peakSlots(events)).toBe(1);
		expect(
			peakSlots([
				...events,
				...events,
				{
					title: 'Other',
					source_conflict: false,
					number: null,
					start: 0,
					stop: 20,
					source: 'other'
				}
			])
		).toBe(2);
	});
});

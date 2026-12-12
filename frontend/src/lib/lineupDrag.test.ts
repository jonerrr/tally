import { describe, expect, test } from 'vitest';
import type { UnpublishedEntry, UnpublishedGroup } from './editor';
import {
	computeDrop,
	ROW_HEIGHT,
	type DragState,
	type GroupRange,
	type LineupListRow
} from './lineupDrag';

function entry(id: string): UnpublishedEntry {
	return {
		id,
		number: '100',
		name: id,
		provider_name: id,
		name_override: null,
		category: null,
		available: true,
		has_logo: false,
		guide_id: null,
		guide_name: null,
		guide_override: null,
		guide_status: 'no_guide_id'
	};
}

const g1: UnpublishedGroup = {
	id: 'g1',
	name: 'One',
	start_number: 100,
	entries: [entry('e1'), entry('e2')]
};
const g2: UnpublishedGroup = {
	id: 'g2',
	name: 'Two',
	start_number: 200,
	entries: []
};
const groups = [g1, g2];

const rows: LineupListRow[] = [
	{ kind: 'group', key: 'g1', group: g1, groupIndex: 0, collapsed: false, overlapping: false },
	{
		kind: 'entry',
		key: 'e1',
		group: g1,
		groupIndex: 0,
		entry: g1.entries[0],
		entryIndex: 0,
		number: '100'
	},
	{
		kind: 'entry',
		key: 'e2',
		group: g1,
		groupIndex: 0,
		entry: g1.entries[1],
		entryIndex: 1,
		number: '101'
	},
	{ kind: 'group', key: 'g2', group: g2, groupIndex: 1, collapsed: false, overlapping: false },
	{ kind: 'empty-group', key: 'g2-empty', group: g2, groupIndex: 1 }
];

const groupRanges: GroupRange[] = [
	{ groupId: 'g1', startRow: 0, endRow: 3 },
	{ groupId: 'g2', startRow: 3, endRow: 5 }
];

const entryDrag: DragState = {
	mode: 'entry',
	entryIds: ['e1'],
	label: 'e1',
	pointerId: 1,
	startX: 0,
	startY: 0,
	clientX: 0,
	clientY: 0,
	active: true
};

const groupDrag: DragState = {
	mode: 'group',
	groupId: 'g1',
	label: 'One',
	pointerId: 1,
	startX: 0,
	startY: 0,
	clientX: 0,
	clientY: 0,
	active: true
};

describe('computeDrop', () => {
	test('returns null for an empty lineup', () => {
		expect(computeDrop(20, 0, 0, entryDrag, [], [], 0, [])).toBeNull();
	});

	test('computes entry drop before/after entries, accounting for scrollTop and empty groups', () => {
		// Lower half of row 1 (e1) -> insertIndex 1
		expect(
			computeDrop(ROW_HEIGHT * 1.75, 0, 0, entryDrag, rows, groups, rows.length, groupRanges)
		).toEqual({
			mode: 'entry',
			groupId: 'g1',
			insertIndex: 1,
			indicatorY: ROW_HEIGHT * 2,
			highlightGroupId: null
		});

		// Hovering row 4 (empty-group for g2) using scrollTop offset
		expect(
			computeDrop(
				ROW_HEIGHT * 2.5,
				0,
				ROW_HEIGHT * 2,
				entryDrag,
				rows,
				groups,
				rows.length,
				groupRanges
			)
		).toEqual({
			mode: 'entry',
			groupId: 'g2',
			insertIndex: 0,
			indicatorY: null,
			highlightGroupId: 'g2'
		});

		// Past bottom clamps to end of last group
		expect(
			computeDrop(ROW_HEIGHT * 10, 0, 0, entryDrag, rows, groups, rows.length, groupRanges)
		).toEqual({
			mode: 'entry',
			groupId: 'g2',
			insertIndex: 0,
			indicatorY: rows.length * ROW_HEIGHT,
			highlightGroupId: null
		});
	});

	test('suppresses no-op group drops and detects valid group moves', () => {
		// Dropping g1 before index 0 or 1 is a no-op
		expect(computeDrop(10, 0, 0, groupDrag, rows, groups, rows.length, groupRanges)).toBeNull();

		// Dropping g1 past midpoint of g2 moves it to targetIndex 2
		expect(
			computeDrop(ROW_HEIGHT * 4.5, 0, 0, groupDrag, rows, groups, rows.length, groupRanges)
		).toEqual({
			mode: 'group',
			targetIndex: 2,
			indicatorY: rows.length * ROW_HEIGHT
		});
	});
});

import { describe, expect, test } from 'vitest';
import { applyRange, type SelectionAnchor } from './selection';

const rows = ['a', 'b', 'c', 'd', 'e'].map((id) => ({ id }));

describe('applyRange', () => {
	test('selects forward and backward ranges while preserving base items', () => {
		const checked = new Set(['e']);
		const anchor: SelectionAnchor = { id: 'b', base: new Set(['e']), mode: 'add' };

		expect(applyRange(checked, rows, 'd', anchor)).toBe(true);
		expect([...checked].toSorted()).toEqual(['b', 'c', 'd', 'e']);

		expect(applyRange(checked, rows, 'a', anchor)).toBe(true);
		expect([...checked].toSorted()).toEqual(['a', 'b', 'e']);
	});

	test('removes a range while restoring prior base selections outside the range', () => {
		const checked = new Set(['a', 'b', 'c', 'd']);
		const anchor: SelectionAnchor = {
			id: 'd',
			base: new Set(['a', 'b', 'c', 'd']),
			mode: 'remove'
		};

		expect(applyRange(checked, rows, 'b', anchor)).toBe(true);
		expect([...checked]).toEqual(['a']);

		expect(applyRange(checked, rows, 'c', anchor)).toBe(true);
		expect([...checked]).toEqual(['a', 'b']);
	});

	test('returns false without mutating checked when anchor or target is absent', () => {
		const checked = new Set(['a']);
		const anchor: SelectionAnchor = { id: 'missing', base: new Set(['a']), mode: 'add' };

		expect(applyRange(checked, rows, 'c', anchor)).toBe(false);
		expect(applyRange(checked, rows, 'missing', { ...anchor, id: 'a' })).toBe(false);
		expect([...checked]).toEqual(['a']);
	});
});

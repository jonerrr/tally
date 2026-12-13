import { expect, test, vi } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import PoolTitles from './PoolTitles.svelte';
import type { PoolSettings, UnpublishedGroup } from './editor';

function fixture() {
	const pool: PoolSettings = {
		slots: 1,
		filter_mode: 'exclude',
		deduplicate: false,
		rules: '^NFL Football'
	};
	const group: UnpublishedGroup = {
		id: 'sports',
		name: 'Sports',
		start_number: 900,
		pool,
		entries: [
			{
				id: 'a',
				number: '#1',
				name: 'FOX',
				provider_name: 'FOX',
				name_override: null,
				category: null,
				available: true,
				has_logo: false,
				guide_id: 'fox',
				guide_name: 'FOX',
				guide_override: null,
				guide_status: 'matched'
			}
		]
	};
	return group;
}
test('switching filter mode keeps rules and reverses the scan totals', async () => {
	const group = fixture();
	const pool = group.pool!;
	const onchange = vi.fn();
	const view = await render(PoolTitles, { guideGeneration: 0, group, disabled: false, onchange });
	const request = vi.spyOn(window, 'fetch').mockResolvedValueOnce(
		Response.json({
			total: 5,
			matched: 2,
			counts: [2],
			suggestions: [{ title: 'NFL Football', count: 2, pattern: '^NFL Football$', matches: [0] }]
		})
	);
	try {
		await page.getByRole('button', { name: 'Find titles' }).click();
		await expect.element(page.getByRole('status')).toHaveTextContent('3 of 5 listings kept');
		await page.getByRole('combobox', { name: 'Title filter' }).selectOptions('include');
		expect(onchange).toHaveBeenCalledWith({ filter_mode: 'include' });
		await view.rerender({ group: { ...group, pool: { ...pool, filter_mode: 'include' } } });
		await expect.element(page.getByRole('textbox')).toHaveValue(pool.rules);
		await expect.element(page.getByRole('status')).toHaveTextContent('2 of 5 listings kept');
		expect(request).toHaveBeenCalledTimes(1);
		await view.rerender({ guideGeneration: 1 });
		await expect.element(page.getByRole('checkbox')).not.toBeInTheDocument();
		await expect.element(page.getByRole('status')).not.toBeInTheDocument();
	} finally {
		request.mockRestore();
	}
});

test('selecting and clearing the last include rule restores all listings', async () => {
	const group = fixture();
	const pool: PoolSettings = { ...group.pool!, rules: '', filter_mode: 'include' };
	const onchange = vi.fn();
	const view = await render(PoolTitles, {
		guideGeneration: 0,
		group: { ...group, pool },
		disabled: false,
		onchange
	});
	const report = (matches: number[]) =>
		Response.json({
			total: 5,
			matched: 0,
			counts: [],
			suggestions: [{ title: 'News', count: 2, pattern: '^News$', matches }]
		});
	const request = vi
		.spyOn(window, 'fetch')
		.mockResolvedValueOnce(report([]))
		.mockResolvedValueOnce(report([0]))
		.mockResolvedValueOnce(report([]));
	try {
		await page.getByRole('button', { name: 'Find titles' }).click();
		const box = page.getByRole('checkbox');
		await box.click();
		expect(onchange).toHaveBeenCalledWith({ rules: '^News$' });
		await view.rerender({ group: { ...group, pool: { ...pool, rules: '^News$' } } });
		await expect.element(box).toBeChecked();
		await expect.element(page.getByText(/Rules changed/)).toBeVisible();
		await box.click();
		expect(onchange).toHaveBeenLastCalledWith({ rules: '' });
		await view.rerender({ group: { ...group, pool } });
		await expect.element(box).not.toBeChecked();
		await expect.element(page.getByText(/All listings will be kept/)).toBeVisible();
		await expect.element(page.getByText('5 of 5 listings kept')).toBeVisible();
	} finally {
		request.mockRestore();
	}
});

test('a late scan cannot replace validation errors and corrected rules recover', async () => {
	const group = fixture();
	const onchange = vi.fn();
	const view = await render(PoolTitles, { guideGeneration: 0, group, disabled: false, onchange });
	const pending = Promise.withResolvers<Response>();
	const request = vi
		.spyOn(window, 'fetch')
		.mockReturnValueOnce(pending.promise)
		.mockResolvedValueOnce(
			Response.json({ error: 'Title filter line 1: invalid pattern' }, { status: 400 })
		)
		.mockResolvedValueOnce(Response.json({ suggestions: [], counts: null, total: 0, matched: 0 }));
	try {
		await page.getByRole('button', { name: 'Find titles' }).click();
		const input = page.getByRole('textbox');
		await input.fill('[');
		await view.rerender({ group: { ...group, pool: { ...group.pool!, rules: '[' } } });
		await expect
			.element(page.getByRole('alert'))
			.toHaveTextContent('Sports · Title filter line 1: invalid pattern');
		pending.resolve(Response.json({ suggestions: [], counts: [], total: 9, matched: 2 }));
		await input.fill('News');
		await view.rerender({ group: { ...group, pool: { ...group.pool!, rules: 'News' } } });
		await vi.waitFor(() => expect(request).toHaveBeenCalledTimes(3));
		await expect.element(page.getByRole('alert')).not.toBeInTheDocument();
		await expect.element(page.getByRole('status')).not.toBeInTheDocument();
	} finally {
		request.mockRestore();
	}
});

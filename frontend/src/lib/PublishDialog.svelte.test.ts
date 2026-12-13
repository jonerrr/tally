import { describe, expect, test, vi } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import PublishDialog from './PublishDialog.svelte';
import type { LineupDiff, PublishedChannel, UnpublishedGroup } from './editor';

const addedChannel: PublishedChannel = {
	id: 'ch-1',
	number: '100',
	name: 'News HD',
	category: 'News',
	has_logo: false,
	guide_id: 'news-hd'
};

const removedChannel: PublishedChannel = {
	id: 'ch-2',
	number: '101',
	name: 'Old Channel',
	category: null,
	has_logo: false,
	guide_id: null
};

const groups: UnpublishedGroup[] = [
	{
		id: 'g1',
		name: 'General',
		start_number: 100,
		entries: []
	}
];

describe('PublishDialog', () => {
	test('opens modal dialog, displays diff sections, and triggers confirm/cancel', async () => {
		const onclose = vi.fn();
		const onconfirm = vi.fn();
		const diff: LineupDiff = {
			pools: [{ id: 'p1', name: 'Sports', changes: ['Title filter changed'] }],
			added: [addedChannel],
			changed: [
				{
					channel: { ...addedChannel, id: 'ch-3', number: '102', name: 'Movies HD' },
					previous: { ...addedChannel, id: 'ch-3', number: '102', name: 'Movies' },
					fields: ['Name']
				}
			],
			removed: [removedChannel],
			hasChanges: true
		};

		render(PublishDialog, {
			groups,
			schedules: {},
			diff,
			disabled: false,
			onclose,
			onconfirm
		});

		await expect.element(page.getByRole('heading', { name: 'Changes for Plex' })).toBeVisible();
		await expect.element(page.getByText('Sports · Pool changes')).toBeVisible();
		await expect.element(page.getByText('Adding (1)')).toBeVisible();
		await expect.element(page.getByText('Changing (1)')).toBeVisible();
		await expect.element(page.getByText('Removing from Plex (1)')).toBeVisible();

		await page.getByRole('button', { name: 'Publish to Plex' }).click();
		expect(onconfirm).toHaveBeenCalledTimes(1);

		await page.getByRole('button', { name: 'Cancel' }).click();
		expect(onclose).toHaveBeenCalledTimes(1);
	});

	test('disables publish when there are no changes', async () => {
		render(PublishDialog, {
			groups,
			schedules: {},
			diff: { pools: [], added: [], changed: [], removed: [], hasChanges: false },
			disabled: false,
			onclose: vi.fn(),
			onconfirm: vi.fn()
		});

		await expect
			.element(page.getByText('Your lineup matches what is currently live on Plex.'))
			.toBeVisible();
		await expect.element(page.getByRole('button', { name: 'Publish to Plex' })).toBeDisabled();
	});
});

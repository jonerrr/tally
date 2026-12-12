import { expect, test } from '@playwright/test';

const catalog = [
	{
		id: 'ch-news',
		name: 'Global News HD',
		category: 'News',
		suggested_category: 'News',
		guide_id: 'guide-news',
		guide_name: 'Global News',
		guide_ambiguous: false,
		has_logo: false
	},
	{
		id: 'ch-sports',
		name: 'Ice Hockey Network',
		category: 'Sports',
		suggested_category: 'Sports',
		guide_id: 'guide-sports',
		guide_name: 'Ice Hockey',
		guide_ambiguous: false,
		has_logo: false
	}
];

test('loads catalog, adds a channel, saves draft, and publishes lineup', async ({ page }) => {
	const consoleErrors: string[] = [];
	page.on('console', (msg) => {
		if (msg.type() === 'error') consoleErrors.push(msg.text());
	});
	page.on('pageerror', (err) => consoleErrors.push(err.message));

	let savedDraft: { groups: unknown[] } = { groups: [] };
	let unpublishedGroups: unknown[] = [];

	await page.route('**/api/**', async (route) => {
		const req = route.request();
		const url = new URL(req.url());
		const path = url.pathname;

		if (path === '/api/editor' && req.method() === 'GET') {
			await route.fulfill({
				json: {
					tuner_url: 'http://127.0.0.1:5004',
					catalog_ready: true,
					refresh_available: false,
					unpublished: unpublishedGroups,
					draft: savedDraft,
					has_publication: false
				}
			});
			return;
		}
		if (path === '/api/catalog' && req.method() === 'GET') {
			await route.fulfill({ json: catalog });
			return;
		}
		if (path === '/api/unpublished' && req.method() === 'PUT') {
			savedDraft = req.postDataJSON();
			const group = (
				savedDraft.groups as Array<{
					id: string;
					name: string;
					start_number: number;
					entries: Array<{
						id: string;
						name: string | null;
						category: string | null;
						guide_id: string | null;
					}>;
				}>
			)[0];
			unpublishedGroups = [
				{
					id: group.id,
					name: group.name,
					start_number: group.start_number,
					pool: null,
					entries: group.entries.map((entry, idx) => {
						const ch = catalog.find((c) => c.id === entry.id)!;
						return {
							id: ch.id,
							number: String(group.start_number + idx),
							name: entry.name ?? ch.name,
							provider_name: ch.name,
							name_override: entry.name,
							category: entry.category ?? ch.suggested_category,
							available: true,
							has_logo: false,
							guide_id: ch.guide_id,
							guide_name: ch.guide_name,
							guide_override: entry.guide_id,
							guide_status: 'matched'
						};
					})
				}
			];
			await route.fulfill({ json: unpublishedGroups });
			return;
		}
		if (path === '/api/publish-preview' && req.method() === 'POST') {
			await route.fulfill({
				json: {
					groups: unpublishedGroups,
					lineup: {
						channels: [
							{
								id: 'ch-sports',
								number: '100',
								name: 'Ice Hockey Network',
								category: 'Sports',
								has_logo: false,
								guide_id: 'guide-sports'
							}
						]
					},
					guide_revision: 'rev-1',
					schedules: {}
				}
			});
			return;
		}
		if (path === '/api/publish' && req.method() === 'POST') {
			await route.fulfill({
				json: { channels: 1, channels_with_programs: 1, programs: 12 }
			});
			return;
		}

		await route.fulfill({
			status: 404,
			json: { error: `Unhandled route ${req.method()} ${path}` }
		});
	});

	await page.goto('/');

	await expect(page.getByRole('heading', { name: 'Lineup' })).toBeVisible();
	await expect(page.getByText('2 channels')).toBeVisible();

	await page.getByPlaceholder('Channel name or category').fill('Hockey');
	await expect(page.getByText('1 of 2')).toBeVisible();

	await page.getByRole('button', { name: 'Add Ice Hockey Network' }).click();
	await expect(page.getByText('Unsaved')).toBeVisible();

	await page.getByRole('button', { name: 'Save' }).click();
	await expect(page.getByText('Lineup saved.')).toBeVisible();
	await expect(page.getByText('Unsaved')).toBeHidden();

	await page.getByRole('button', { name: 'Publish', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'Changes for Plex' })).toBeVisible();
	await expect(page.getByText('Adding (1)')).toBeVisible();

	await page.getByRole('button', { name: 'Publish to Plex' }).click();
	await expect(
		page.getByText('Published 1 channel · 12 listings · 1 with guide data.')
	).toBeVisible();
	await expect(page.getByText('1 live on Plex')).toBeVisible();
	expect(consoleErrors).toEqual([]);
});

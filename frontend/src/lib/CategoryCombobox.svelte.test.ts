import { describe, expect, test, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import CategoryCombobox from './CategoryCombobox.svelte';

const categories = [
	{ name: '', channels: 4 },
	{ name: 'News', channels: 12 },
	{ name: 'Sports', channels: 8 }
];

describe('CategoryCombobox', () => {
	test('opens, filters, navigates by keyboard, and selects categories', async () => {
		const onchange = vi.fn();
		render(CategoryCombobox, {
			categories,
			totalChannels: 24,
			value: null,
			onchange,
			labelId: 'cat-label'
		});

		const input = page.getByRole('combobox');
		await expect.element(input).toBeVisible();
		await input.click();

		const listbox = page.getByRole('listbox', { name: 'Catalog categories' });
		await expect.element(listbox).toBeVisible();

		await expect.element(page.getByRole('option', { name: /All categories/ })).toBeVisible();
		await expect.element(page.getByRole('option', { name: /Uncategorized/ })).toBeVisible();
		await expect.element(page.getByRole('option', { name: /Sports/ })).toBeVisible();

		await userEvent.fill(input, 'sp');
		await expect.element(page.getByRole('option', { name: /Sports/ })).toBeVisible();
		await expect.element(page.getByRole('option', { name: /News/ })).not.toBeInTheDocument();

		await userEvent.keyboard('{Enter}');
		expect(onchange).toHaveBeenCalledWith('Sports');
		await expect.element(listbox).not.toBeInTheDocument();
	});

	test('supports selecting Uncategorized and clearing selection', async () => {
		const onchange = vi.fn();
		render(CategoryCombobox, {
			categories,
			totalChannels: 24,
			value: 'News',
			onchange,
			labelId: 'cat-label'
		});

		await page.getByRole('button', { name: 'Clear category filter' }).click();
		expect(onchange).toHaveBeenCalledWith(null);

		await page.getByRole('combobox').click();
		await page.getByRole('option', { name: /Uncategorized/ }).click();
		expect(onchange).toHaveBeenCalledWith('');
	});
});

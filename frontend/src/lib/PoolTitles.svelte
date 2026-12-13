<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import { api, jsonRequest, type PoolSettings, type UnpublishedGroup } from './editor';

	let {
		guideGeneration,
		group,
		disabled,
		onchange
	}: {
		guideGeneration: number;
		group: UnpublishedGroup;
		disabled: boolean;
		onchange: (changes: Partial<Pick<PoolSettings, 'filter_mode' | 'rules'>>) => void;
	} = $props();

	type Suggestion = { title: string; count: number; pattern: string; matches: number[] };
	type Report = {
		suggestions: Suggestion[];
		counts: number[] | null;
		total: number;
		matched: number;
	};
	let scanningKey = $state<string | null>(null);
	let errorState = $state<{ key: string; message: string } | null>(null);
	let scanResult = $state<(Report & { key: string; rules: string; validated: string }) | null>(
		null
	);
	let timer: ReturnType<typeof setTimeout>;
	let request: AbortController | undefined;
	const text = $derived(group.pool?.rules ?? '');
	const lines = $derived(text.split('\n'));
	const rules = $derived(
		lines.map((line, index) => ({ line: line.trim(), index })).filter((rule) => rule.line)
	);
	const guides = $derived(group.entries.flatMap((row) => (row.guide_id ? [row.guide_id] : [])));
	const guidesKey = $derived(`${guideGeneration}\0${group.id}\0${guides.join('\0')}`);
	const scanning = $derived(scanningKey === guidesKey);
	const error = $derived(errorState?.key === guidesKey ? errorState.message : '');

	const activeScan = $derived(scanResult?.key === guidesKey ? scanResult : null);
	const titles = $derived(activeScan?.suggestions ?? []);
	const countsStale = $derived(activeScan && activeScan.rules !== text);
	const validating = $derived(activeScan && activeScan.validated !== text);
	const include = $derived(group.pool?.filter_mode === 'include');
	const kept = $derived.by(() => {
		if (!activeScan || countsStale || error) return null;
		if (!rules.length) return activeScan.total;
		return include ? activeScan.matched : activeScan.total - activeScan.matched;
	});
	const visiblePatterns = $derived(new Set(titles.map((row) => row.pattern.toLowerCase())));
	const extraRules = $derived(
		rules
			.map((rule, position) => ({ ...rule, position }))
			.filter((rule) => !visiblePatterns.has(rule.line.toLowerCase()))
	);

	let expanded = $state(untrack(() => rules.length > 0));
	onDestroy(() => {
		request?.abort();
		clearTimeout(timer);
	});

	async function query(value: string, body: { guide_ids: string[] } | { titles: string[] }) {
		clearTimeout(timer);
		request?.abort();
		const current = new AbortController();
		request = current;
		const key = guidesKey;
		scanningKey = 'guide_ids' in body ? key : null;
		errorState = null;
		try {
			const report = await api<Report>('/pool-titles', {
				...jsonRequest('POST', { rules: value, ...body }),
				signal: current.signal
			});
			if (!current.signal.aborted && key === guidesKey) return report;
		} catch (failure) {
			if (!current.signal.aborted && key === guidesKey) {
				errorState = {
					key,
					message: failure instanceof Error ? failure.message : 'Could not read titles.'
				};
				expanded = true;
			}
		} finally {
			if (!current.signal.aborted) scanningKey = null;
		}
	}

	async function scan() {
		const key = guidesKey;
		const value = text;
		const report = await query(value, { guide_ids: guides });
		if (report) scanResult = { ...report, key, rules: value, validated: value };
	}

	async function validate(value: string) {
		const report = await query(value, { titles: titles.map((row) => row.title) });
		if (!report || !activeScan) return;
		activeScan.validated = value;
		activeScan.suggestions.forEach((row, i) => {
			row.matches = report.suggestions[i].matches;
		});
	}

	function edit(value: string, immediate = false) {
		request?.abort();
		scanningKey = null;
		clearTimeout(timer);
		errorState = null;
		onchange({ rules: value });
		if (immediate) void validate(value);
		else timer = setTimeout(() => void validate(value), 250);
	}

	function remove(index: number) {
		edit(lines.filter((_, i) => i !== index).join('\n'), true);
	}

	function toggle(pattern: string, checked: boolean) {
		if (checked) {
			edit(text + (text && !text.endsWith('\n') ? '\n' : '') + pattern, true);
		} else {
			const target = pattern.toLowerCase();
			edit(lines.filter((line) => line.trim().toLowerCase() !== target).join('\n'), true);
		}
	}
</script>

<div class="titles">
	<label>
		Title filter
		<select
			{disabled}
			value={group.pool?.filter_mode}
			onchange={(event) =>
				onchange({ filter_mode: event.currentTarget.value === 'include' ? 'include' : 'exclude' })}
		>
			<option value="include">Include only matching</option>
			<option value="exclude">Exclude matching</option>
		</select>
	</label>
	<button
		type="button"
		class="editor-button small"
		onclick={scan}
		disabled={disabled || scanning || !guides.length}
	>
		{scanning ? 'Checking…' : titles.length ? 'Refresh counts' : 'Find titles'}
	</button>

	{#if !guides.length}
		<p class="muted">Map a source to a guide to find titles.</p>
	{/if}
	{#each titles as { title, count, pattern, matches } (title)}
		{const custom = $derived(
			!validating && matches.some((i) => rules[i]?.line.toLowerCase() !== pattern.toLowerCase())
		)}
		<label class="check-label">
			<input
				type="checkbox"
				disabled={disabled || scanning || !!validating || custom || !!error}
				checked={validating
					? rules.some((rule) => rule.line.toLowerCase() === pattern.toLowerCase())
					: matches.length > 0}
				onchange={(event) => toggle(pattern, event.currentTarget.checked)}
			/>
			<span>{title}{custom ? ' · matched by rule' : ''}</span>
			<span>×{count}</span>
		</label>
	{/each}

	{#if include && !rules.length}
		<p role="status">No rules selected. All listings will be kept.</p>
	{/if}
	{#if countsStale && !error}
		<p role="status">Rules changed. Refresh counts to see updated totals.</p>
	{:else if activeScan && kept !== null}
		<p role="status">
			{activeScan.total
				? `${kept} of ${activeScan.total} listings kept`
				: 'No timed listings found. Check the source guide mappings.'}
		</p>
	{/if}
	{#if activeScan && activeScan.total}
		<p class="muted">Counts are before merging duplicates and assigning slots.</p>
	{/if}
	<details bind:open={expanded}>
		<summary>Advanced rules ({rules.length})</summary>
		<label>
			One case-insensitive regex per line
			<textarea
				rows="4"
				{disabled}
				spellcheck="false"
				value={group.pool?.rules ?? ''}
				aria-invalid={!!error}
				placeholder={include ? '^NFL Football' : '^No Event Today$\n^Signing Off$'}
				oninput={(event) => edit(event.currentTarget.value)}></textarea>
		</label>
		<p class="muted">A title can match any rule. Leave blank to keep all listings.</p>
		{#each extraRules as rule (rule.index)}
			{const count = $derived(countsStale ? undefined : activeScan?.counts?.[rule.position])}
			<div class="rule">
				<code>{rule.line}</code>
				<span>
					{count === undefined ? '' : `${count} ${count === 1 ? 'match' : 'matches'}`}
				</span>
				<button
					type="button"
					class="editor-button small"
					{disabled}
					aria-label={`Remove ${rule.line}`}
					onclick={() => remove(rule.index)}
				>
					Remove
				</button>
			</div>
		{/each}
	</details>
	{#if error}<p role="alert">{group.name} · {error}</p>{/if}
</div>

<style>
	.titles {
		display: grid;
		gap: var(--space-2);
		font-size: var(--text-small);
		min-width: 0;
	}
	button {
		justify-self: start;
	}
	.check-label,
	.rule {
		display: grid;
		grid-template-columns: auto 1fr auto;
		gap: var(--space-2);
		align-items: center;
		overflow-wrap: anywhere;
	}
	.rule {
		grid-template-columns: 1fr auto auto;
	}
	summary {
		cursor: pointer;
	}
	details[open] {
		display: grid;
		gap: var(--space-2);
	}

	[role='alert'] {
		color: var(--color-danger);
		font-family: var(--font-mono);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	textarea {
		display: block;
		margin-block: var(--space-2);
		width: 100%;
		resize: vertical;
		background: var(--color-page);
		color: var(--color-text);
		font-family: var(--font-mono);
		border: var(--border);
		border-radius: var(--radius-control);
		padding: var(--space-2);
	}
</style>

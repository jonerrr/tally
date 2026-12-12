<script lang="ts">
  import { onDestroy } from 'svelte';
  import { api, jsonRequest, type UnpublishedGroup } from './editor';

  let { group, disabled, onchange }: {
    group: UnpublishedGroup;
    disabled: boolean;
    onchange: (value: string) => void;
  } = $props();

  type Suggestion = { title: string; count: number; pattern: string; matches: number[] };
  type Report = { suggestions: Suggestion[]; counts: number[] | null };
  let scanningKey = $state<string | null>(null);
  let errorState = $state<{ key: string; message: string } | null>(null);
  let scanResult = $state<{
    key: string;
    titles: Suggestion[];
    counts: Record<string, number>;
    message: string;
    stale: boolean;
  }>({
    key: '',
    titles: [],
    counts: {},
    message: '',
    stale: false
  });
  let timer: ReturnType<typeof setTimeout>;
  let request: AbortController | undefined;
  const lines = $derived(group.pool?.exclusions.split('\n') ?? []);
  const rules = $derived(lines.map((line, index) => ({ line: line.trim(), index })).filter((rule) => rule.line));
  const guides = $derived(group.entries.flatMap((row) => row.guide_id ? [row.guide_id] : []));
  const guidesKey = $derived(`${group.id}\0${guides.join('\0')}`);
  const scanning = $derived(scanningKey === guidesKey);
  const error = $derived(errorState?.key === guidesKey ? errorState.message : '');
  const activeScan = $derived(scanResult.key === guidesKey ? scanResult : null);
  const titles = $derived(activeScan?.titles ?? []);
  const ruleCounts = $derived(activeScan?.counts ?? {});
  const countsStale = $derived(activeScan?.stale ?? false);
  const message = $derived(activeScan?.message ?? '');
  const visiblePatterns = $derived(new Set(titles.map((row) => row.pattern.toLowerCase())));
  const extraRules = $derived(rules.filter((rule) => !visiblePatterns.has(rule.line.toLowerCase())));

  onDestroy(() => {
    request?.abort();
    clearTimeout(timer);
  });

  async function check(scan: boolean) {
    clearTimeout(timer);
    request?.abort();
    const current = new AbortController();
    request = current;
    const key = guidesKey;
    const prevTitles = titles;
    const prevCounts = ruleCounts;
    const activeRules = rules;
    if (scan) scanningKey = key;
    errorState = null;
    try {
      const report = await api<Report>('/pool-titles', {
        ...jsonRequest('POST', {
          exclusions: group.pool?.exclusions ?? '',
          guide_ids: scan ? guides : [],
          titles: scan ? [] : prevTitles.map((row) => row.title)
        }),
        signal: current.signal
      });
      if (current.signal.aborted || key !== guidesKey) return;
      const nextTitles = scan
        ? report.suggestions
        : report.suggestions.map((row, i) => ({ ...row, count: prevTitles[i]?.count ?? row.count }));
      let nextCounts = prevCounts;
      let nextStale = activeScan?.stale ?? false;
      if (scan && report.counts) {
        const mapped: Record<string, number> = Object.create(null);
        activeRules.forEach((rule, index) => {
          const count = report.counts?.[index];
          if (count !== undefined) mapped[rule.line] = count;
        });
        nextCounts = mapped;
        nextStale = false;
      }
      const nextMessage = scan && !nextTitles.length
        ? 'No timed listings found. Check the source guide mappings.'
        : '';
      scanResult = {
        key,
        titles: nextTitles,
        counts: nextCounts,
        message: nextMessage,
        stale: nextStale
      };
    } catch (failure) {
      if (!current.signal.aborted && key === guidesKey) {
        errorState = {
          key,
          message: failure instanceof Error ? failure.message : 'Could not read titles.'
        };
      }
    } finally {
      if (!current.signal.aborted && scan && scanningKey === key) {
        scanningKey = null;
      }
    }
  }

  function edit(value: string, immediate = false) {
    request?.abort();
    clearTimeout(timer);
    if (scanResult.key === guidesKey) {
      scanResult = { ...scanResult, stale: true };
    }
    onchange(value);
    if (immediate) {
      void check(false);
    } else {
      timer = setTimeout(() => void check(false), 250);
    }
  }

  function remove(index: number) {
    edit(lines.filter((_, i) => i !== index).join('\n'), true);
  }

  function toggle(pattern: string, checked: boolean) {
    if (checked) {
      const text = group.pool?.exclusions ?? '';
      edit(text + (text && !text.endsWith('\n') ? '\n' : '') + pattern, true);
    } else {
      const target = pattern.toLowerCase();
      edit(lines.filter((line) => line.trim().toLowerCase() !== target).join('\n'), true);
    }
  }
</script>

<div class="titles">
  <strong>Exclude titles</strong>
  <button type="button" class="editor-button small" onclick={() => check(true)}
    disabled={disabled || scanning || !guides.length}>
    {scanning ? 'Checking…' : titles.length ? 'Refresh titles and counts' : 'Find titles to exclude'}
  </button>
  {#if message}<p role="status">{message}</p>{/if}
  {#each titles as { title, count, pattern, matches } (title)}
    {const custom = $derived(matches.some((i) => rules[i]?.line.toLowerCase() !== pattern.toLowerCase()))}
    <label class="check-label">
      <input type="checkbox" disabled={disabled || scanning || custom || !!error} checked={matches.length > 0}
        onchange={(event) => toggle(pattern, event.currentTarget.checked)} />
      <span>{title}{custom ? ' · excluded by rule' : ''}</span>
      <span>×{count}</span>
    </label>
  {/each}
  {#each extraRules as rule (rule.index)}
    {const count = $derived(Object.hasOwn(ruleCounts, rule.line) ? ruleCounts[rule.line] : undefined)}
    <div class="rule">
      <code>{rule.line}</code>
      <span class={{ stale: countsStale }}>
        {count === undefined ? '' : `${count} ${count === 1 ? 'match' : 'matches'}`}
      </span>
      <button type="button" class="editor-button small" {disabled} aria-label={`Remove ${rule.line}`} onclick={() => remove(rule.index)}>Remove</button>
    </div>
  {/each}
  <details>
    <summary>Advanced exclusions</summary>
    <label>
      One case-insensitive regular expression per line
      <textarea rows="4" {disabled} spellcheck="false" value={group.pool?.exclusions ?? ''}
        aria-invalid={!!error} placeholder="^No Event Today$&#10;^Signing Off$"
        oninput={(event) => edit(event.currentTarget.value)}
      ></textarea>
    </label>
  </details>
  {#if error}<p role="alert">{group.name} · {error}</p>{/if}
</div>

<style>
  .titles { display: grid; gap: var(--space-2); font-size: var(--text-small); min-width: 0; }
  button { justify-self: start; }
  .check-label, .rule {
    display: grid;
    grid-template-columns: auto 1fr auto;
    gap: var(--space-2);
    align-items: center;
    overflow-wrap: anywhere;
  }
  .rule { grid-template-columns: 1fr auto auto; }
  .stale { color: var(--color-muted); }
  summary { cursor: pointer; color: var(--color-accent); margin-bottom: var(--space-2); }
  [role="alert"] {
    color: var(--color-danger);
    font-family: var(--font-mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  textarea {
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

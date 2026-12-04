<script lang="ts">
  import { untrack } from 'svelte';
  import { toggleRange } from './selection';
  import { SvelteSet } from 'svelte/reactivity';
  import { api, debouncedRequest, hideBrokenIcon, logoUrl, type CatalogChannel, type CatalogPage, type Category } from './editor';

  let { selected, onadd, disabled, refreshTick = 0 }:
    { selected: Set<string>; onadd: (channels: CatalogChannel[]) => void; disabled: boolean; refreshTick?: number } = $props();

  const limit = 25;
  let categories = $state<Category[]>([]);
  let query = $state('');
  let category = $state<string | null>(null);
  let offset = $state(0);
  let result = $state<CatalogPage>({ channels: [], total: 0 });
  let loading = $state(true);
  let error = $state('');
  let categoryError = $state('');
  let anchor: string | null = null;
  const checked = new SvelteSet<string>();
  const availableRows = $derived(result.channels.filter((channel) => !selected.has(channel.id)));
  const checkedRows = $derived(availableRows.filter((channel) => checked.has(channel.id)));

  const fetcher = debouncedRequest<CatalogPage>(
    (value) => {
      if (offset > 0 && offset >= value.total) {
        offset = Math.max(0, Math.floor((value.total - 1) / limit) * limit);
        search();
        return;
      }
      result = value;
    },
    (message) => { error = message; },
    () => { loading = false; }
  );

  $effect(() => {
    void refreshTick;
    const request = new AbortController();
    untrack(() => {
      categoryError = '';
      void api<Category[]>('/categories', { signal: request.signal })
        .then((value) => {
          if (request.signal.aborted) return;
          categories = value;
          if (category !== null && !value.some((item) => item.name === category)) {
            category = null;
            offset = 0;
            search();
          }
        })
        .catch((failure) => { if (!request.signal.aborted) categoryError = failure.message; });
      search();
    });
    return () => { request.abort(); fetcher.cancel(); };
  });

  function search() {
    anchor = null;
    checked.clear();
    const params = new URLSearchParams({ q: query, offset: String(offset), limit: String(limit) });
    if (category !== null) params.set('category', category);
    loading = true;
    error = '';
    fetcher.run(`/catalog?${params}`);
  }

  function addRows(rows: CatalogChannel[]) {
    for (const row of rows) checked.delete(row.id);
    onadd(rows);
  }

  function toggleRow(id: string, extend: boolean) {
    anchor = toggleRange(checked, availableRows, id, anchor, extend);
  }

  function checkPage(enabled: boolean) {
    anchor = null;
    checked.clear();
    if (enabled) {
      for (const row of availableRows) checked.add(row.id);
    }
  }
</script>

<section class="editor-panel catalog" aria-labelledby="catalog-heading">
  <div class="panel-heading">
    <div>
      <h2 id="catalog-heading">Catalog</h2>
    </div>
    {#if !loading && !error}<span class="count">{result.total.toLocaleString()} channels</span>{/if}
  </div>
  <div class="panel-filters filters">
    <label>
      Search catalog
      <input type="search" placeholder="Channel name or category"
        bind:value={() => query, (value) => { query = value; offset = 0; search(); }} />
    </label>
    <label>
      <span id="catalog-category-label">Category</span>
      <select aria-labelledby="catalog-category-label"
        bind:value={() => category, (value) => { category = value; offset = 0; search(); }}>
        <option value={null}>All categories</option>
        {#each categories as item (item.name)}
          <option value={item.name}>{item.name || 'Uncategorized'} ({item.channels})</option>
        {/each}
      </select>
    </label>
  </div>
  {#if categoryError}<p class="panel-message error" role="status">{categoryError}</p>{/if}
  <div class="results" aria-busy={loading}>
    {#if loading}
      <p class="panel-message muted" role="status">Searching channels…</p>
    {:else if error}
      <p class="panel-message error" role="alert">{error}</p>
    {:else if !result.channels.length}
      <p class="panel-message muted" role="status">No channels match your filters.</p>
    {:else}
      {#if availableRows.length}
        <div class="batch-controls">
          {const allChecked = $derived(checkedRows.length === availableRows.length)}
          <label class="check-label">
            <input type="checkbox" checked={allChecked} indeterminate={checkedRows.length > 0 && !allChecked}
              {disabled} onchange={(event) => checkPage(event.currentTarget.checked)} />
            Select this page
          </label>
          <button class={['editor-button small batch-add', { unselected: !checkedRows.length }]}
            data-max-label={`Add selected (${limit})`} type="button"
            disabled={disabled || !checkedRows.length} onclick={() => addRows(checkedRows)}>
            <span>Add selected ({checkedRows.length})</span>
          </button>
        </div>
      {/if}
      <ul class="channel-list">
        {#each result.channels as channel (channel.id)}
          <li class="batch-row">
            {const inLineup = $derived(selected.has(channel.id))}
            <div class="channel-row-info">
              <input class="row-hit" type="checkbox" aria-label={`Select ${channel.name}`} checked={!inLineup && checked.has(channel.id)}
                disabled={disabled || inLineup}
                onclick={(event) => toggleRow(channel.id, event.shiftKey)} />
              <span class="row-check" aria-hidden="true"></span>
              {#if channel.has_logo}
                <img class="channel-icon" src={logoUrl(channel.id)} alt="" loading="lazy" width="24" height="24"
                  onerror={hideBrokenIcon} />
              {/if}
              <div class="channel-summary">
                <strong>{channel.name}</strong>
                <span>{channel.category || 'Uncategorized'}</span>
              </div>
            </div>
            <button class="editor-button small" type="button" disabled={disabled || inLineup}
              aria-label={inLineup ? `${channel.name} added` : `Add ${channel.name}`}
              onclick={() => addRows([channel])}>{inLineup ? 'Added' : 'Add'}</button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  {#if result.total > limit}
    <div class="pagination">
      <p class="muted">{offset + 1}–{Math.min(offset + limit, result.total)} of {result.total.toLocaleString()}</p>
      <div class="actions">
        <button class="editor-button small" type="button" disabled={loading || offset === 0}
          onclick={() => { offset -= limit; search(); }}>Previous</button>
        <button class="editor-button small" type="button" disabled={loading || offset + limit >= result.total}
          onclick={() => { offset += limit; search(); }}>Next</button>
      </div>
    </div>
  {/if}
</section>

<style>
  .catalog {
    display: flex;
    flex-direction: column;
    min-height: 0;
    container-type: inline-size;
  }
  .filters {
    display: grid;
    gap: var(--space-2);
  }
  @container (inline-size >= 29rem) {
    .filters { grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr); }
  }
  .results {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .channel-list {
    flex: 1;
    min-height: 0;
    padding: 0;
    margin: 0;
    list-style: none;
    max-height: 32rem;
    overflow-y: auto;
    scrollbar-gutter: stable;
  }
  .channel-list li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-block-start: var(--border);
  }
  .channel-row-info {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }
  .channel-summary { display: grid; gap: 0.125rem; min-width: 0; overflow-wrap: anywhere; }
  .channel-summary span { color: var(--color-muted); font-size: var(--text-small); }
  .batch-controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    padding: 0 var(--space-3) var(--space-2);
  }
  .check-label { display: flex; align-items: center; gap: var(--space-2); }
  .batch-add {
    display: inline-grid;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .batch-add::before, .batch-add span { grid-area: 1 / 1; }
  .batch-add::before { content: attr(data-max-label); visibility: hidden; }
  .batch-add.unselected { visibility: hidden; }
  .pagination {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    margin-block-start: auto;
    border-block-start: var(--border);
    font-size: var(--text-small);
  }
  @media (width >= 65rem) {
    .catalog { height: 100%; }
    .channel-list { max-height: none; }
  }
</style>

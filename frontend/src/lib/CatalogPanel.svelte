<script lang="ts">
  import { onMount } from 'svelte';
  import { api, debouncedRequest, hideBrokenIcon, logoUrl, type CatalogChannel, type CatalogPage, type Category } from './editor';

  let { selected, onadd, disabled }:
    { selected: Set<string>; onadd: (channel: CatalogChannel) => void; disabled: boolean } = $props();

  const limit = 25;
  let categories = $state<Category[]>([]);
  let query = $state('');
  let category = $state<string | null>(null);
  let offset = $state(0);
  let result = $state<CatalogPage>({ channels: [], total: 0 });
  let loading = $state(true);
  let error = $state('');
  let categoryError = $state('');

  const fetcher = debouncedRequest<CatalogPage>(
    (value) => { result = value; },
    (message) => { error = message; },
    () => { loading = false; }
  );

  onMount(() => {
    const request = new AbortController();
    void api<Category[]>('/categories', { signal: request.signal })
      .then((value) => { if (!request.signal.aborted) categories = value; })
      .catch((failure) => { if (!request.signal.aborted) categoryError = failure.message; });
    search();
    return () => { request.abort(); fetcher.cancel(); };
  });

  function search() {
    const params = new URLSearchParams({ q: query, offset: String(offset), limit: String(limit) });
    if (category !== null) params.set('category', category);
    loading = true;
    error = '';
    fetcher.run(`/catalog?${params}`);
  }
</script>

<section class="editor-panel catalog" aria-labelledby="catalog-heading">
  <div class="panel-heading">
    <div>
      <h2 id="catalog-heading">Catalog</h2>
    </div>
    {#if !loading && !error}<span class="count">{result.total.toLocaleString()} channels</span>{/if}
  </div>
  <div class="filters">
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
      <ul class="channel-list">
        {#each result.channels as channel (channel.id)}
          <li>
            <div class="channel-row-info">
              {#if channel.has_logo}
                <img class="channel-icon" src={logoUrl(channel.id)} alt="" loading="lazy" width="24" height="24"
                  onerror={hideBrokenIcon} />
              {/if}
              <div class="channel-summary">
                <strong>{channel.name}</strong>
                <span>{channel.category || 'Uncategorized'}</span>
              </div>
            </div>
            <button class="editor-button small" type="button" disabled={disabled || selected.has(channel.id)}
              aria-label={selected.has(channel.id) ? `${channel.name} added` : `Add ${channel.name}`}
              onclick={() => onadd(channel)}>{selected.has(channel.id) ? 'Added' : 'Add'}</button>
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
    padding: 0 var(--space-3) var(--space-3);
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

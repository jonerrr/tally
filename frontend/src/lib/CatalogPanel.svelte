<script lang="ts">
  import { untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import CategoryCombobox, { type ComboboxCategory } from './CategoryCombobox.svelte';
  import VirtualList from './VirtualList.svelte';
  import { applyRange, type SelectionAnchor } from './selection';
  import {
    groupRangeLabel,
    hideBrokenIcon,
    logoUrl,
    normalizeSearch,
    type CatalogChannel,
    type UnpublishedGroup
  } from './editor';

  type IndexedCatalogChannel = CatalogChannel & { searchText: string };

  let {
    channels,
    catalogReady,
    groups,
    destinationGroupId,
    ondestinationchange,
    selected,
    onadd,
    disabled
  }: {
    channels: CatalogChannel[];
    catalogReady: boolean;
    groups: UnpublishedGroup[];
    destinationGroupId: string | null;
    ondestinationchange: (groupId: string) => void;
    selected: Set<string>;
    onadd: (channels: CatalogChannel[]) => void;
    disabled: boolean;
  } = $props();

  let query = $state('');
  let category = $state<string | null>(null);
  let anchor: SelectionAnchor | null = null;
  let listRef = $state<VirtualList<IndexedCatalogChannel>>();
  const checked = new SvelteSet<string>();

  const categoryCollator = new Intl.Collator('en', { sensitivity: 'base' });

  const allChannels = $derived<IndexedCatalogChannel[]>(
    channels.map((row) => ({
      ...row,
      searchText: normalizeSearch(`${row.name} ${row.category}`)
    }))
  );

  const categories = $derived.by<ComboboxCategory[]>(() => {
    const counts = new Map<string, number>();
    for (const channel of allChannels) {
      counts.set(channel.category, (counts.get(channel.category) ?? 0) + 1);
    }
    return [...counts.entries()]
      .map(([name, count]) => ({ name, channels: count }))
      .toSorted((a, b) => {
        const cmp = categoryCollator.compare(a.name, b.name);
        if (cmp !== 0) return cmp;
        return a.name < b.name ? -1 : a.name > b.name ? 1 : 0;
      });
  });

  const normalizedQuery = $derived(normalizeSearch(query));

  const filteredChannels = $derived.by(() => {
    return allChannels.filter((channel) => {
      if (category !== null && channel.category !== category) return false;
      if (normalizedQuery && !channel.searchText.includes(normalizedQuery)) return false;
      return true;
    });
  });

  const availableRows = $derived(filteredChannels.filter((channel) => !selected.has(channel.id)));
  const checkedRows = $derived(availableRows.filter((channel) => checked.has(channel.id)));

  $effect(() => {
    const list = channels;
    untrack(() => {
      if (category !== null && !list.some((row) => row.category === category)) {
        category = null;
      }
      anchor = null;
      checked.clear();
    });
  });

  function clearFilterState() {
    anchor = null;
    checked.clear();
    listRef?.scrollToTop();
  }

  function addRows(rows: CatalogChannel[]) {
    if (rows.length > 100 && !window.confirm(`Add ${rows.length.toLocaleString()} channels to your lineup?`)) {
      return;
    }
    for (const row of rows) {
      checked.delete(row.id);
      if (anchor?.id === row.id) anchor = null;
    }
    onadd(rows);
  }

  function handleRowClick(id: string, event: MouseEvent & { currentTarget: HTMLInputElement }) {
    if (event.shiftKey && anchor && availableRows.some((row) => row.id === anchor!.id)) {
      if (applyRange(checked, availableRows, id, anchor)) {
        event.currentTarget.checked = checked.has(id);
        return;
      }
    }
    const enable = !checked.has(id);
    if (enable) checked.add(id);
    else checked.delete(id);
    anchor = { id, base: new Set(checked), mode: enable ? 'add' : 'remove' };
    event.currentTarget.checked = checked.has(id);
  }

  function checkAll(enabled: boolean) {
    anchor = null;
    checked.clear();
    if (enabled) {
      for (const row of availableRows) checked.add(row.id);
    }
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !checkedRows.length) return;
    if (
      event.target instanceof HTMLElement
      && event.target.closest('dialog, input:not([type="checkbox"]), select, textarea')
    ) {
      return;
    }
    event.preventDefault();
    anchor = null;
    checked.clear();
  }
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<section class="editor-panel catalog" aria-labelledby="catalog-heading">
  <div class="panel-heading">
    <div>
      <h2 id="catalog-heading">Catalog</h2>
    </div>
    <span class="count">
      {#if catalogReady}
        {#if filteredChannels.length !== allChannels.length}
          {filteredChannels.length.toLocaleString()} of {allChannels.length.toLocaleString()}
        {:else}
          {allChannels.length.toLocaleString()} channels
        {/if}
      {:else}
        Unavailable
      {/if}
    </span>
  </div>
  {#if !catalogReady}
    <p class="panel-message muted" role="status">The channel catalog is currently unavailable.</p>
  {:else}
    <div class="panel-filters filters">
      <label>
        Search catalog
        <input
          type="search"
          placeholder="Channel name or category"
          bind:value={
            () => query,
            (value) => {
              query = value;
              clearFilterState();
            }
          }
        />
      </label>
      <label>
        <span id="catalog-category-label">Category</span>
        <CategoryCombobox
          {categories}
          totalChannels={allChannels.length}
          value={category}
          labelId="catalog-category-label"
          onchange={(next) => {
            category = next;
            clearFilterState();
          }}
        />
      </label>
      {#if groups.length > 0}
        <label class="destination-field">
          Add to group
          <select
            value={destinationGroupId ?? ''}
            {disabled}
            onchange={(event) => ondestinationchange(event.currentTarget.value)}
          >
            {#each groups as group (group.id)}
              <option value={group.id}>
                {group.name || 'Untitled group'} ({group.pool ? `Pool · ${groupRangeLabel(group)}` : `starts at ${group.start_number}`})
              </option>
            {/each}
          </select>
        </label>
      {/if}
    </div>
    <div class="results">
      {#if !filteredChannels.length}
        <p class="panel-message muted" role="status">No channels match your filters.</p>
      {:else}
        <div class="batch-controls">
          {const allChecked = $derived(availableRows.length > 0 && checkedRows.length === availableRows.length)}
          <label class="check-label">
            <input
              type="checkbox"
              checked={allChecked}
              indeterminate={checkedRows.length > 0 && !allChecked}
              disabled={disabled || availableRows.length === 0}
              onchange={(event) => checkAll(event.currentTarget.checked)}
            />
            Select all ({availableRows.length.toLocaleString()})
          </label>
          <button
            class={['editor-button small batch-add', { unselected: !checkedRows.length }]}
            data-max-label={`Add selected (${Math.max(999, allChannels.length)})`}
            type="button"
            disabled={disabled || !checkedRows.length}
            tabindex={checkedRows.length ? undefined : -1}
            aria-hidden={!checkedRows.length}
            onclick={() => addRows(checkedRows)}
          >
            <span>Add selected ({checkedRows.length})</span>
          </button>
        </div>
        <VirtualList
          bind:this={listRef}
          items={filteredChannels}
          itemHeight={56}
          getKey={(channel) => channel.id}
          class="channel-list"
          role="list"
          ariaLabel="Catalog channels"
        >
          {#snippet row(channel)}
            {const inLineup = $derived(selected.has(channel.id))}
            <div class="catalog-row batch-row" role="listitem">
              <div class="channel-row-info">
                <input
                  class="row-hit"
                  type="checkbox"
                  aria-label={`Select ${channel.name}`}
                  checked={!inLineup && checked.has(channel.id)}
                  disabled={disabled || inLineup}
                  onclick={(event) => handleRowClick(channel.id, event)}
                />
                {#if channel.has_logo}
                  <img
                    class="channel-icon"
                    src={logoUrl(channel.id)}
                    alt=""
                    loading="lazy"
                    width="24"
                    height="24"
                    onerror={hideBrokenIcon}
                  />
                {/if}
                <div class="channel-summary">
                  <strong title={channel.name}>{channel.name}</strong>
                  <span title={channel.category || 'Uncategorized'}>{channel.category || 'Uncategorized'}</span>
                </div>
              </div>
              <button
                class="editor-button small add-btn"
                type="button"
                disabled={disabled || inLineup}
                aria-label={inLineup ? `${channel.name} added` : `Add ${channel.name}`}
                onclick={() => addRows([channel])}
              >{inLineup ? 'Added' : 'Add'}</button>
            </div>
          {/snippet}
        </VirtualList>
      {/if}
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
    .filters {
      grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr);
    }
    .destination-field {
      grid-column: 1 / -1;
    }
  }
  .results {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .catalog :global(.channel-list) {
    flex: 1;
    min-height: 0;
    max-height: 32rem;
    scrollbar-gutter: stable;
    user-select: none;
  }
  .catalog-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    height: 100%;
    padding: 0 var(--space-3);
    border-block-start: var(--border);
  }
  .channel-row-info {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    flex: 1;
  }
  .channel-summary {
    display: grid;
    gap: 0.1rem;
    min-width: 0;
  }
  .channel-summary strong,
  .channel-summary span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .channel-summary span {
    color: var(--color-muted);
    font-size: var(--text-small);
  }
  .add-btn {
    flex: none;
    min-width: 4.5rem;
  }
  .batch-controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2) var(--space-3);
    padding: 0 var(--space-3) var(--space-2);
  }
  .check-label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    white-space: nowrap;
  }
  .batch-add {
    display: inline-grid;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .batch-add::before,
  .batch-add span {
    grid-area: 1 / 1;
  }
  .batch-add::before {
    content: attr(data-max-label);
    visibility: hidden;
  }
  .batch-add.unselected {
    visibility: hidden;
  }
  @media (width >= 65rem) {
    .catalog {
      height: 100%;
    }
    .catalog :global(.channel-list) {
      max-height: none;
    }
  }
</style>

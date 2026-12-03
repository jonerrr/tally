<script lang="ts">
  import GuidePicker from './GuidePicker.svelte';
  import ChannelTest from './ChannelTest.svelte';
  import {
    channelChanges, displayName, hideBrokenIcon, logoUrl, plexCategories, sortedChannels,
    type PublishedChannel, type UnpublishedChannel
  } from './editor';

  let { channels, removed, selectedId, disabled, published, onselect, onedit, onremove, onrestore }:
    {
      channels: UnpublishedChannel[];
      removed: PublishedChannel[];
      selectedId: string;
      disabled: boolean;
      published: Map<string, PublishedChannel> | null;
      onselect: (id: string) => void;
      onedit: (id: string, changes: Partial<UnpublishedChannel>) => void;
      onremove: (id: string) => void;
      onrestore: (channel: PublishedChannel) => void;
    } = $props();

  let query = $state('');
  const normalizedQuery = $derived(query.trim().toLowerCase());
  const selected = $derived(channels.find((channel) => channel.id === selectedId));
  const filtered = $derived(sortedChannels(channels).filter((row) =>
    `${row.number} ${displayName(row)} ${row.category ?? ''}`
      .toLowerCase().includes(normalizedQuery)
  ));
  const visibleRemoved = $derived(removed.filter((row) =>
    `${row.number} ${row.name} ${row.category ?? ''}`
      .toLowerCase().includes(normalizedQuery)
  ));

  function rowStatus(row: UnpublishedChannel): 'live' | 'new' | 'edited' {
    if (!published) return 'new';
    const current = published.get(row.id);
    if (!current) return 'new';
    return channelChanges(row, current).length > 0 ? 'edited' : 'live';
  }

  function statusSummary(row: UnpublishedChannel) {
    if (!published) return 'New · not yet published to Plex';
    const current = published.get(row.id);
    if (!current) return 'New · will be added on publish';
    const fields = channelChanges(row, current);
    if (!fields.length) return 'Live on Plex';
    const details = fields.map((field) => {
      if (field === 'Number' && current.number !== row.number.trim()) {
        return `Number (${current.number} → ${row.number.trim() || '—'})`;
      }
      if (field === 'Name') {
        return `Name (${current.name} → ${displayName(row)})`;
      }
      return field;
    });
    return `Edited: ${details.join(', ')}`;
  }
</script>

<section class="editor-panel lineup" aria-labelledby="lineup-heading">
  <div class="panel-heading">
    <div>
      <h2 id="lineup-heading">Your lineup</h2>
    </div>
    <span class="count">
      {channels.length} channels{#if removed.length} · {removed.length} removing{/if}
    </span>
  </div>
  {#if !channels.length && !removed.length}
    <p class="panel-message muted">Add a channel from the source catalog.</p>
  {:else}
    <div class="split">
      <div class="list-panel">
        <label class="filter">
          Search lineup
          <input type="search" placeholder="Number, name or category" bind:value={query} />
        </label>
        <div class="rows-scroll">
          {#if !filtered.length && !visibleRemoved.length}
            <p class="panel-message muted">No channels match.</p>
          {:else}
            {#if filtered.length}
              <ul class="rows">
                {#each filtered as row (row.id)}
                  {@const status = rowStatus(row)}
                  <li>
                    <button class="channel-row" type="button" aria-pressed={selectedId === row.id}
                      onclick={() => onselect(row.id)}>
                      <span class="number">{row.number || '—'}</span>
                      {#if row.has_logo}
                        <img class="channel-icon" src={logoUrl(row.id)} alt="" loading="lazy" width="22" height="22"
                          onerror={hideBrokenIcon} />
                      {/if}
                      <span class="row-text">
                        <strong>{displayName(row)}</strong>
                        {#if row.category}<small>{row.category}</small>{/if}
                      </span>
                      {#if status === 'live'}
                        <span class="live-dot" title="Live on Plex" aria-label="Live on Plex"></span>
                      {:else if status === 'new'}
                        <span class="badge new">New</span>
                      {:else}
                        <span class="badge edited">Edited</span>
                      {/if}
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
            {#if visibleRemoved.length}
              <div class="removed-section">
                <h3>Removing from Plex ({visibleRemoved.length})</h3>
                <ul class="rows">
                  {#each visibleRemoved as row (row.id)}
                    <li class="removed-row">
                      <span class="number">{row.number}</span>
                      {#if row.has_logo}
                        <img class="channel-icon" src={logoUrl(row.id)} alt="" loading="lazy" width="22" height="22"
                          onerror={hideBrokenIcon} />
                      {/if}
                      <span class="row-text">
                        <strong>{row.name}</strong>
                        {#if row.category}<small>{row.category}</small>{/if}
                      </span>
                      <button class="editor-button small" type="button" {disabled}
                        onclick={() => onrestore(row)}>Restore</button>
                    </li>
                  {/each}
                </ul>
              </div>
            {/if}
          {/if}
        </div>
      </div>
      <div class="channel-form">
        {#if selected}
          {@const channel = selected}
          {@const status = rowStatus(channel)}
          <div class="inspector-header">
            {#if channel.has_logo}
              <img class="channel-icon" src={logoUrl(channel.id)} alt="" width="32" height="32"
                onerror={hideBrokenIcon} />
            {/if}
            <div class="inspector-title">
              <h3>{displayName(channel)}</h3>
              <p class={['status-line', { live: status === 'live', edited: status !== 'live' }]}>
                {statusSummary(channel)}
              </p>
            </div>
          </div>
          {#if !channel.available}
            <p class="notice">This channel is missing from the source catalog. Remove it before publishing.</p>
          {/if}
          <div class="fields">
            <label>
              Number
              <input value={channel.number} placeholder="e.g. 415" inputmode="decimal" disabled={disabled}
                oninput={(event) => onedit(channel.id, { number: event.currentTarget.value })} />
            </label>
            <label>
              Category
              <select value={channel.category ?? ''} disabled={disabled}
                onchange={(event) => onedit(channel.id, { category: event.currentTarget.value || null })}>
                <option value="">None</option>
                {#each plexCategories as item (item)}
                  <option value={item}>{item}</option>
                {/each}
              </select>
            </label>
            <label class="display-name">
              Display name
              <input value={channel.name_override ?? ''} placeholder={channel.provider_name} disabled={disabled}
                oninput={(event) => onedit(channel.id, { name_override: event.currentTarget.value || null })} />
            </label>
          </div>
          {#key channel.id}
            <GuidePicker {channel} {disabled}
              onchange={(entry) => onedit(channel.id, {
                guide_override: entry?.id ?? null,
                guide_id: entry?.id ?? null,
                guide_name: entry?.name ?? null,
                guide_status: entry ? 'matched' : 'no_guide_id'
              })} />
            <ChannelTest id={channel.id} {disabled} />
          {/key}
          <button class="editor-button danger small remove" type="button" {disabled}
            onclick={() => onremove(channel.id)}>Remove from lineup</button>
        {:else}
          <p class="muted">Select a channel to edit its number, name, category, or guide match.</p>
        {/if}
      </div>
    </div>
  {/if}
</section>

<style>
  .lineup {
    display: flex;
    flex-direction: column;
    min-height: 0;
    container-type: inline-size;
  }
  .split {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    flex: 1;
    min-height: 0;
    border-block-start: var(--border);
  }
  .list-panel {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .filter { padding: var(--space-3) var(--space-4); }
  .rows-scroll {
    flex: 1;
    min-height: 0;
    max-height: 22rem;
    overflow-y: auto;
    scrollbar-gutter: stable;
  }
  .rows {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .rows li { border-block-start: var(--border); }
  .channel-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-2) var(--space-4);
    border: 0;
    background: var(--color-surface);
    color: var(--color-text);
    text-align: start;
    cursor: pointer;
    overflow-wrap: anywhere;
  }
  .channel-row:hover, .channel-row[aria-pressed=true] { background: var(--color-selected); }
  .row-text { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .row-text small { display: block; color: var(--color-muted); }
  .number {
    flex: none;
    min-width: 2.75rem;
    font: var(--text-small) var(--font-mono);
    color: var(--color-accent);
  }
  .live-dot {
    flex: none;
    width: 0.5rem;
    height: 0.5rem;
    border-radius: 50%;
    background: var(--color-live);
  }
  .badge {
    flex: none;
    padding: 0.1rem 0.45rem;
    border-radius: 999px;
    font-size: 0.72rem;
    font-weight: var(--weight-semibold);
  }
  .badge.new { background: var(--color-live-bg); color: var(--color-live); }
  .badge.edited { background: var(--color-selected); color: var(--color-accent); }
  .removed-section {
    border-block-start: var(--border);
    background: color-mix(in oklab, var(--color-danger-bg) 40%, var(--color-surface));
  }
  .removed-section h3 {
    padding: var(--space-2) var(--space-4);
    font-size: 0.78rem;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--color-danger);
  }
  .removed-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-4);
  }
  .removed-row .number, .removed-row strong {
    text-decoration: line-through;
    color: var(--color-muted);
  }
  .channel-form {
    display: grid;
    align-content: start;
    gap: var(--space-4);
    min-width: 0;
    min-height: 0;
    padding: var(--space-3) var(--space-4);
    border-block-start: var(--border);
  }
  .inspector-header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
  }
  .inspector-title { min-width: 0; overflow-wrap: anywhere; }
  .inspector-title h3 { font-size: 1.05rem; line-height: 1.3; }
  .status-line { font-size: var(--text-small); color: var(--color-muted); }
  .status-line.live { color: var(--color-live); }
  .status-line.edited { color: var(--color-accent); }
  .fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.5fr);
    gap: var(--space-3);
  }
  .display-name { grid-column: 1 / -1; }
  .notice {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-control);
    background: var(--color-notice-bg);
    color: var(--color-notice);
    font-size: var(--text-small);
  }
  .remove { justify-self: start; }
  @container (inline-size >= 36rem) {
    .split { grid-template-columns: minmax(0, 0.9fr) minmax(0, 1.1fr); }
    .channel-form { border-block-start: 0; border-inline-start: var(--border); }
  }
  @media (width >= 65rem) {
    .lineup { height: 100%; }
    .rows-scroll { max-height: none; }
    .channel-form { overflow-y: auto; }
  }
</style>

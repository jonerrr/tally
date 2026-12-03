<script lang="ts">
  import { toggleRange } from './selection';
  import { SvelteSet } from 'svelte/reactivity';
  import GuidePicker from './GuidePicker.svelte';
  import ChannelTest from './ChannelTest.svelte';
  import {
    catalogAnnouncement, channelChanges, displayName, eventScheduleLabel, formatEventTime,
    hideBrokenIcon, logoUrl, plexCategories, sortedChannels,
    type EventSchedules, type PublishedChannel, type UnpublishedChannel
  } from './editor';

  let { channels, removed, selectedId, disabled, published, schedules, schedulesLoading, onselect, onedit, onremove, onrestore }:
    {
      channels: UnpublishedChannel[];
      removed: PublishedChannel[];
      selectedId: string;
      disabled: boolean;
      published: Map<string, PublishedChannel> | null;
      schedules: EventSchedules | null;
      schedulesLoading: boolean;
      onselect: (id: string) => void;
      onedit: (ids: string[], changes: Partial<UnpublishedChannel>) => void;
      onremove: (ids: string[]) => void;
      onrestore: (channels: PublishedChannel[]) => boolean;
    } = $props();

  let query = $state('');
  let anchor: string | null = null;
  const checked = new SvelteSet<string>();
  let selectedAction = $state('');
  const normalizedQuery = $derived(query.trim().toLowerCase());
  const channel = $derived(channels.find((row) => row.id === selectedId));
  const filtered = $derived(sortedChannels(channels).filter((row) =>
    `${row.number} ${displayName(row)} ${row.category ?? ''}`
      .toLowerCase().includes(normalizedQuery)
  ));
  const visibleRemoved = $derived(removed.filter((row) =>
    `${row.number} ${row.name} ${row.category ?? ''}`
      .toLowerCase().includes(normalizedQuery)
  ));
  const checkedDraft = $derived(filtered.filter((row) => checked.has(row.id)).map((row) => row.id));
  const checkedRemoved = $derived(visibleRemoved.filter((row) => checked.has(row.id)));
  const batchAction = $derived(
    selectedAction === 'restore'
      ? (checkedRemoved.length > 0 ? 'restore' : '')
      : (checkedDraft.length > 0 ? selectedAction : '')
  );
  const canApply = $derived(batchAction !== '');

  function clearBatch() {
    anchor = null;
    checked.clear();
    selectedAction = '';
  }

  function toggleRow(id: string, extend: boolean) {
    anchor = toggleRange(checked, [...filtered, ...visibleRemoved], id, anchor, extend);
  }

  function checkVisible(enabled: boolean) {
    anchor = null;
    checked.clear();
    if (enabled) {
      for (const row of [...filtered, ...visibleRemoved]) checked.add(row.id);
    }
  }

  function applyBatch() {
    if (!canApply) return;
    switch (batchAction) {
      case 'restore':
        if (!onrestore(checkedRemoved)) return;
        break;
      case 'remove':
        onremove(checkedDraft);
        break;
      case 'event':
      case 'regular':
        onedit(checkedDraft, { event_slot: batchAction === 'event' });
        break;
      default:
        onedit(checkedDraft, { category: batchAction.slice('category:'.length) || null });
    }
    clearBatch();
  }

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
        {const visibleCount = $derived(filtered.length + visibleRemoved.length)}
        <label class="panel-filters">
          Search lineup
          <input type="search" placeholder="Number, name or category"
            bind:value={() => query, (value) => { query = value; clearBatch(); }} />
        </label>
        {#if visibleCount}
          {const checkedCount = $derived(checkedDraft.length + checkedRemoved.length)}
          {const allChecked = $derived(checkedCount === visibleCount)}
          <div class="batch-controls">
            <label class="check-label">
              <input type="checkbox" checked={allChecked} indeterminate={checkedCount > 0 && !allChecked} {disabled}
                onchange={(event) => checkVisible(event.currentTarget.checked)} />
              Select visible
            </label>
            {#if checkedCount}
              <span class="muted" role="status">{checkedCount} selected</span>
              <select aria-label="Batch action" bind:value={() => batchAction, (value) => { selectedAction = value; }} {disabled}>
                <option value="">Choose action</option>
                <optgroup label="Set category" disabled={!checkedDraft.length}>
                  <option value="category:">Clear category</option>
                  {#each plexCategories as item (item)}
                    <option value={`category:${item}`}>{item}</option>
                  {/each}
                </optgroup>
                <optgroup label="Lineup" disabled={!checkedDraft.length}>
                  <option value="event">Mark as event slots</option>
                  <option value="regular">Mark as regular channels</option>
                  <option value="remove">Remove from draft</option>
                </optgroup>
                <option value="restore" disabled={!checkedRemoved.length}>Restore to draft</option>
              </select>
              <button class="editor-button small" type="button" disabled={disabled || !canApply} onclick={applyBatch}>Apply</button>
            {/if}
          </div>
        {/if}
        <div class="rows-scroll">
          {#if !visibleCount}
            <p class="panel-message muted">No channels match.</p>
          {:else}
            {#if filtered.length}
              <ul class="rows">
                {#each filtered as row (row.id)}
                  <li class={['lineup-row', { checked: checked.has(row.id) }]}>
                    {const name = $derived(displayName(row))}
                    <label class="row-checkbox">
                      <input class="row-hit" type="checkbox" aria-label={`Select ${name}`} checked={checked.has(row.id)} {disabled}
                        onclick={(event) => toggleRow(row.id, event.shiftKey)} />
                      <span class="row-check" aria-hidden="true"></span>
                    </label>
                    <button class="channel-row" type="button" aria-pressed={selectedId === row.id}
                      onclick={() => onselect(row.id)}>
                      {const status = $derived(rowStatus(row))}
                      <span class="number">{row.number || '—'}</span>
                      {#if row.has_logo}
                        <img class="channel-icon" src={logoUrl(row.id)} alt="" loading="lazy" width="22" height="22"
                          onerror={hideBrokenIcon} />
                      {/if}
                      <span class="row-text">
                        <strong>{name}</strong>
                        {#if row.category}<small>{row.category}</small>{/if}
                        {#if row.event_slot}<small>{eventScheduleLabel(row, schedules, schedulesLoading)}</small>{/if}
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
                    <li class="removed-row batch-row">
                      <input class="row-hit" type="checkbox" aria-label={`Select removed channel ${row.name}`} checked={checked.has(row.id)} {disabled}
                        onclick={(event) => toggleRow(row.id, event.shiftKey)} />
                      <span class="row-check" aria-hidden="true"></span>
                      <span class="number">{row.number}</span>
                      {#if row.has_logo}
                        <img class="channel-icon" src={logoUrl(row.id)} alt="" loading="lazy" width="22" height="22"
                          onerror={hideBrokenIcon} />
                      {/if}
                      <span class="row-text">
                        <strong>{row.name}</strong>
                        {#if row.category}<small>{row.category}</small>{/if}
                        {#if row.event_slot}<small>{eventScheduleLabel(row, schedules, schedulesLoading)}</small>{/if}
                      </span>
                      <button class="editor-button small" type="button" {disabled}
                        onclick={() => { if (onrestore([row])) checked.delete(row.id); }}>Restore</button>
                    </li>
                  {/each}
                </ul>
              </div>
            {/if}
          {/if}
        </div>
      </div>
      <div class="channel-form">
        {#if channel}
          {const publishedChannel = $derived(published?.get(channel.id))}
          <div class="inspector-header">
            {#if channel.has_logo}
              <img class="channel-icon" src={logoUrl(channel.id)} alt="" width="32" height="32"
                onerror={hideBrokenIcon} />
            {/if}
            <div class="inspector-title">
              {const status = $derived(rowStatus(channel))}
              <h3>{displayName(channel)}</h3>
              <p class={['status-line', { live: status === 'live', edited: status !== 'live' }]}>
                {statusSummary(channel)}
              </p>
            </div>
            <label class="check-label event-toggle">
              <input type="checkbox" checked={channel.event_slot} {disabled}
                onchange={(event) => onedit([channel.id], { event_slot: event.currentTarget.checked })} />
              Event slot
            </label>
          </div>
          {#if !channel.available}
            <p class="notice">This channel is missing from the source catalog. Remove it before publishing.</p>
          {/if}
          <div class="fields">
            <label>
              Number
              <input value={channel.number} placeholder="e.g. 415" inputmode="decimal" disabled={disabled}
                oninput={(event) => onedit([channel.id], { number: event.currentTarget.value })} />
            </label>
            <label>
              Category
              <select value={channel.category ?? ''} disabled={disabled}
                onchange={(event) => onedit([channel.id], { category: event.currentTarget.value || null })}>
                <option value="">None</option>
                {#each plexCategories as item (item)}
                  <option value={item}>{item}</option>
                {/each}
              </select>
            </label>
            <label class="display-name">
              Display name
              <input value={channel.name_override ?? ''}
                placeholder={channel.event_slot ? 'Stable display name (required)' : channel.provider_name}
                required={channel.event_slot} disabled={disabled}
                oninput={(event) => onedit([channel.id], { name_override: event.currentTarget.value || null })} />
            </label>
          </div>
          {#if channel.event_slot || publishedChannel?.event_slot}
            <div class="event-details">
              {#if channel.event_slot}
                {const announcement = $derived(catalogAnnouncement(channel, schedules))}
                <h4>{publishedChannel?.event_slot && publishedChannel.guide_id !== channel.guide_id ? 'Draft event schedule' : 'Event schedule'}</h4>
                <p>{eventScheduleLabel(channel, schedules, schedulesLoading)}</p>
                {#if announcement}<p class="muted">Catalog announcement · {announcement}</p>{/if}
              {/if}
              {#if publishedChannel?.event_slot}
                {#if !channel.event_slot || publishedChannel.guide_id !== channel.guide_id}
                  <h4>Source schedule for published slot</h4>
                  <p>{eventScheduleLabel(publishedChannel, schedules, schedulesLoading)}</p>
                {/if}
                {#if schedules?.published_updated_at != null}
                  <p class="muted">Published guide built {formatEventTime(schedules.published_updated_at)}</p>
                {/if}
              {/if}
              {#if schedules?.guide_updated_at != null}
                <p class="muted">Source guide imported {formatEventTime(schedules.guide_updated_at)}{schedules.stale ? ' · stale' : ''}</p>
              {:else if schedules?.stale}
                <p class="muted">The last guide refresh failed.</p>
              {/if}
            </div>
          {/if}
          {#key channel.id}
            <GuidePicker {channel} {disabled}
              onchange={(entry) => onedit([channel.id], {
                guide_override: entry?.id ?? null,
                guide_id: entry?.id ?? null,
                guide_name: entry?.name ?? null,
                guide_status: entry ? 'matched' : 'no_guide_id'
              })} />
            <ChannelTest id={channel.id} {disabled} />
          {/key}
          <button class="editor-button danger small remove" type="button" {disabled}
            onclick={() => { onremove([channel.id]); checked.delete(channel.id); }}>Remove from lineup</button>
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
  }
  .list-panel {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .batch-controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding: 0 var(--space-3) var(--space-2);
  }
  .batch-controls select { width: auto; }
  .check-label { display: flex; align-items: center; gap: var(--space-2); }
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
  .lineup-row {
    display: flex;
    align-items: stretch;
    background: var(--color-surface);
  }
  .lineup-row.checked,
  .lineup-row:has(.channel-row[aria-pressed=true]),
  .lineup-row:has(.channel-row:hover),
  .lineup-row:has(.row-hit:hover:enabled) {
    background: var(--color-selected);
  }
  .channel-row {
    flex: 1;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-2) var(--space-4) var(--space-2) 0;
    border: 0;
    background: transparent;
    color: var(--color-text);
    text-align: start;
    cursor: pointer;
    overflow-wrap: anywhere;
    min-width: 0;
  }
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
  .event-toggle { flex: none; align-self: start; margin-inline-start: auto; }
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
  .event-details { display: grid; gap: 0.25rem; font-size: var(--text-small); overflow-wrap: anywhere; }
  .event-details h4 { font-size: inherit; }
  .notice {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-control);
    background: var(--color-notice-bg);
    color: var(--color-notice);
    font-size: var(--text-small);
  }
  .remove { justify-self: start; }
  @container (inline-size < 36rem) {
    .split { grid-template-rows: min(35dvh, 22rem) minmax(0, 1fr); }
  }
  @container (inline-size >= 36rem) {
    .split { grid-template-columns: minmax(0, 0.9fr) minmax(0, 1.1fr); }
    .channel-form { border-block-start: 0; border-inline-start: var(--border); }
  }
  @media (width >= 65rem) {
    .lineup { height: 100%; }
    .rows-scroll { max-height: none; }
    .channel-form { overflow-y: auto; scrollbar-gutter: stable; }
  }
</style>

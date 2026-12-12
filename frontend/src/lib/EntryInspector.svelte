<script lang="ts">
  import ChannelTest from './ChannelTest.svelte';
  import GuidePicker from './GuidePicker.svelte';
  import {
    displayName,
    entryNumber,
    hideBrokenIcon,
    logoUrl,
    plexCategories,
    type GuideEntry,
    type UnpublishedEntry,
    type UnpublishedGroup
  } from './editor';

  let {
    entry,
    group,
    entryIndex,
    groups,
    status,
    statusSummary,
    poolWarning = null,
    disabled,
    onmovetogroup,
    oneditentry,
    oneditguide,
    onnudge,
    onremove
  }: {
    entry: UnpublishedEntry;
    group: UnpublishedGroup;
    entryIndex: number;
    groups: UnpublishedGroup[];
    status: 'live' | 'new' | 'edited';
    statusSummary: string;
    poolWarning?: string | null;
    disabled: boolean;
    onmovetogroup: (targetGroupId: string) => void;
    oneditentry: (changes: Partial<UnpublishedEntry>) => void;
    oneditguide: (guide: GuideEntry | null) => void;
    onnudge: (delta: -1 | 1) => void;
    onremove: () => void;
  } = $props();
</script>

<div class="inspector-header">
  {#if entry.has_logo}
    <img
      class="channel-icon"
      src={logoUrl(entry.id)}
      alt=""
      width="32"
      height="32"
      onerror={hideBrokenIcon}
    />
  {/if}
  <div class="inspector-title">
    <h3>{displayName(entry)}</h3>
    <p class={['status-line', !group.pool && { live: status === 'live', edited: status !== 'live' }]}>
      {#if group.pool}
        {group.name} · Source priority {entryIndex + 1}
      {:else}
        Ch. {entryNumber(group, entryIndex)} · {group.name} · {statusSummary}
      {/if}
    </p>
  </div>
</div>

{#if !entry.available}
  <p class="danger-notice" role="alert">
    This channel is missing from the source catalog. Remove it before publishing.
  </p>
{:else if poolWarning}
  <p class="warning-notice" role="status">{poolWarning}</p>
{/if}

<div class="fields">
  <label>
    Group
    <select
      value={group.id}
      {disabled}
      onchange={(event) => {
        const targetGroupId = event.currentTarget.value;
        if (targetGroupId !== group.id) onmovetogroup(targetGroupId);
      }}
    >
      {#each groups as candidate (candidate.id)}
        <option value={candidate.id}>{candidate.name || 'Untitled group'}</option>
      {/each}
    </select>
  </label>
  <label>
    Category
    <select
      value={entry.category ?? ''}
      {disabled}
      onchange={(event) => oneditentry({ category: event.currentTarget.value || null })}
    >
      <option value="">None</option>
      {#each plexCategories as item (item)}
        <option value={item}>{item}</option>
      {/each}
    </select>
  </label>
  <label class="display-name">
    {group.pool ? 'Source label' : 'Display name'}
    <input
      value={entry.name_override ?? ''}
      placeholder={entry.provider_name}
      {disabled}
      oninput={(event) => oneditentry({ name_override: event.currentTarget.value || null })}
    />
  </label>
</div>

<div class="position-bar">
  <span class="muted">{group.pool ? 'Priority' : 'Position'} {entryIndex + 1} of {group.entries.length}</span>
  <div class="order-buttons">
    <button
      class="editor-button small"
      type="button"
      disabled={disabled || entryIndex === 0}
      onclick={() => onnudge(-1)}
    >Move up</button>
    <button
      class="editor-button small"
      type="button"
      disabled={disabled || entryIndex >= group.entries.length - 1}
      onclick={() => onnudge(1)}
    >Move down</button>
  </div>
</div>

{#key entry.id}
  <GuidePicker
    channel={entry}
    {disabled}
    onchange={oneditguide}
  />
  <ChannelTest id={entry.id} {disabled} />
{/key}

<button
  class="editor-button danger small remove"
  type="button"
  {disabled}
  onclick={onremove}
>Remove from lineup</button>

<style>
  .inspector-header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
  }
  .inspector-title {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .inspector-title h3 {
    font-size: 1.05rem;
    line-height: 1.3;
  }
  .status-line {
    font-size: var(--text-small);
    color: var(--color-muted);
  }
  .status-line.live {
    color: var(--color-live);
  }
  .status-line.edited {
    color: var(--color-accent);
  }
  .danger-notice,
  .warning-notice {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-control);
    font-size: var(--text-small);
  }
  .danger-notice {
    background: var(--color-danger-bg);
    color: var(--color-danger);
  }
  .warning-notice {
    background: var(--color-notice-bg);
    color: var(--color-notice);
  }
  .fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: var(--space-3);
  }
  .display-name {
    grid-column: 1 / -1;
  }
  .order-buttons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .position-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    font-size: var(--text-small);
  }
  .remove {
    justify-self: start;
  }
</style>

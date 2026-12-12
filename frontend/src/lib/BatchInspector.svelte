<script lang="ts">
  import {
    canNudgeEntries,
    plexCategories,
    type PublishedChannel,
    type UnpublishedEntry,
    type UnpublishedGroup
  } from './editor';

  let {
    groups,
    checkedDraft,
    checkedRemoved,
    disabled,
    onclear,
    onmovetogroup,
    onnudgeentries,
    oneditentries,
    onremovedraft,
    onrestoreremoved
  }: {
    groups: UnpublishedGroup[];
    checkedDraft: UnpublishedEntry[];
    checkedRemoved: PublishedChannel[];
    disabled: boolean;
    onclear: () => void;
    onmovetogroup: (ids: string[], targetGroupId: string) => void;
    onnudgeentries: (ids: string[], delta: -1 | 1) => void;
    oneditentries: (ids: string[], changes: Partial<UnpublishedEntry>) => void;
    onremovedraft: () => void;
    onrestoreremoved: () => void;
  } = $props();

  const checkedDraftIds = $derived(checkedDraft.map((entry) => entry.id));
  const checkedCount = $derived(checkedDraft.length + checkedRemoved.length);

  const batchCategory = $derived.by(() => {
    if (!checkedDraft.length) return '';
    const first = checkedDraft[0].category ?? '';
    return checkedDraft.every((row) => (row.category ?? '') === first) ? first : '__mixed__';
  });

  const batchGroupId = $derived.by(() => {
    if (!checkedDraft.length) return '';
    const ids = new Set(checkedDraftIds);
    let foundGroup: string | null = null;
    for (const group of groups) {
      if (group.entries.some((entry) => ids.has(entry.id))) {
        if (foundGroup !== null) return '__mixed__';
        foundGroup = group.id;
      }
    }
    return foundGroup ?? '';
  });

  const canMoveUp = $derived(canNudgeEntries(groups, checkedDraftIds, -1));
  const canMoveDown = $derived(canNudgeEntries(groups, checkedDraftIds, 1));
</script>

<div class="inspector-header batch-header">
  <div class="inspector-title">
    <h3>{checkedCount} {checkedCount === 1 ? 'channel' : 'channels'} selected</h3>
    <p class="status-line">
      {#if checkedDraft.length && checkedRemoved.length}
        {checkedDraft.length} in lineup · {checkedRemoved.length} removing from Plex
      {:else if checkedRemoved.length}
        Removing from Plex
      {:else}
        In your draft lineup
      {/if}
    </p>
  </div>
  <button class="editor-button small clear-selection" type="button" {disabled} onclick={onclear}>
    Clear selection
  </button>
</div>
{#if checkedDraft.length}
  <div class="batch-section">
    <div class="order-controls">
      <label>
        Move to group
        <select
          value={batchGroupId}
          disabled={disabled || !groups.length}
          onchange={(event) => {
            const targetGroupId = event.currentTarget.value;
            if (!targetGroupId || targetGroupId === '__mixed__') return;
            onmovetogroup(checkedDraftIds, targetGroupId);
          }}
        >
          {#if batchGroupId === '__mixed__'}
            <option value="__mixed__" disabled>Multiple groups</option>
          {/if}
          {#each groups as group (group.id)}
            <option value={group.id}>{group.name || 'Untitled group'}</option>
          {/each}
        </select>
      </label>
      <div class="order-buttons">
        <button
          class="editor-button small"
          type="button"
          disabled={disabled || !canMoveUp}
          onclick={() => onnudgeentries(checkedDraftIds, -1)}
        >Move up</button>
        <button
          class="editor-button small"
          type="button"
          disabled={disabled || !canMoveDown}
          onclick={() => onnudgeentries(checkedDraftIds, 1)}
        >Move down</button>
      </div>
    </div>
    <label>
      Category
      <select
        value={batchCategory}
        {disabled}
        onchange={(event) => {
          const value = event.currentTarget.value;
          if (value === '__mixed__') return;
          oneditentries(checkedDraftIds, { category: value || null });
        }}
      >
        {#if batchCategory === '__mixed__'}
          <option value="__mixed__" disabled>Mixed categories</option>
        {/if}
        <option value="">None</option>
        {#each plexCategories as item (item)}
          <option value={item}>{item}</option>
        {/each}
      </select>
    </label>
    <button class="editor-button danger small remove" type="button" {disabled} onclick={onremovedraft}>
      Remove {checkedDraft.length} {checkedDraft.length === 1 ? 'channel' : 'channels'} from lineup
    </button>
  </div>
{/if}
{#if checkedRemoved.length}
  <div class="batch-section">
    {#if checkedDraft.length}
      <p class="muted section-label">Removing from Plex ({checkedRemoved.length})</p>
    {/if}
    <button class="editor-button small" type="button" {disabled} onclick={onrestoreremoved}>
      Restore {checkedRemoved.length} {checkedRemoved.length === 1 ? 'channel' : 'channels'} to lineup
    </button>
  </div>
{/if}

<style>
  .inspector-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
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
  .clear-selection {
    flex: none;
  }
  .batch-section {
    display: grid;
    gap: var(--space-3);
    justify-items: start;
  }
  .batch-section label {
    width: 100%;
    max-width: 18rem;
  }
  .batch-section + .batch-section {
    padding-block-start: var(--space-3);
    border-block-start: var(--border);
  }
  .section-label {
    font-size: var(--text-small);
    font-weight: var(--weight-semibold);
  }
  .order-controls {
    display: grid;
    gap: var(--space-2);
    width: 100%;
    max-width: 18rem;
  }
  .order-buttons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .remove {
    justify-self: start;
  }
</style>

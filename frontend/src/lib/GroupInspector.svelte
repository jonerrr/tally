<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { groupRangeLabel, type UnpublishedGroup } from './editor';

  let {
    group,
    groupIndex,
    groupCount,
    conflictMessage,
    hasOverlaps,
    focusNameTick = 0,
    disabled,
    oneditgroup,
    onsortgroups,
    onmovegroup,
    onselectentries,
    ondeletegroup,
    onresolveoverlaps
  }: {
    group: UnpublishedGroup;
    groupIndex: number;
    groupCount: number;
    conflictMessage: string | null;
    hasOverlaps: boolean;
    focusNameTick?: number;
    disabled: boolean;
    oneditgroup: (
      groupId: string,
      changes: Partial<Pick<UnpublishedGroup, 'name' | 'start_number'>>
    ) => void;
    onsortgroups: () => void;
    onmovegroup: (groupId: string, targetIndex: number) => void;
    onselectentries: (group: UnpublishedGroup) => void;
    ondeletegroup: (groupId: string) => void;
    onresolveoverlaps: () => void;
  } = $props();

  let nameInput = $state<HTMLInputElement>();
  let startDraft = $state('');
  let startError = $state('');
  let lastSeenTick = 0;

  $effect(() => {
    const currentId = group.id;
    const currentStart = group.start_number;
    void currentId;
    untrack(() => {
      startDraft = String(currentStart);
      startError = '';
    });
  });

  $effect(() => {
    const tickCount = focusNameTick;
    if (tickCount > lastSeenTick) {
      lastSeenTick = tickCount;
      void tick().then(() => {
        nameInput?.focus();
        nameInput?.select();
      });
    }
  });

  function handleStartInput(value: string) {
    startDraft = value;
    const trimmed = value.trim();
    if (/^[1-9]\d*$/.test(trimmed)) {
      const parsed = Number.parseInt(trimmed, 10);
      if (Number.isSafeInteger(parsed) && parsed <= 0xffff_ffff) {
        startError = '';
        if (parsed !== group.start_number) {
          oneditgroup(group.id, { start_number: parsed });
        }
        return;
      }
    }
    startError = 'Enter a whole number of 1 or higher.';
  }

  function commitStartDraft() {
    if (startError) {
      startDraft = String(group.start_number);
      startError = '';
      return;
    }
    onsortgroups();
  }

  function handleDelete() {
    if (
      group.entries.length > 0 &&
      !window.confirm(
        `Delete "${group.name || 'Untitled group'}" and remove its ${group.entries.length} ${group.entries.length === 1 ? 'channel' : 'channels'} from your lineup?`
      )
    ) {
      return;
    }
    ondeletegroup(group.id);
  }
</script>

<div class="inspector-header">
  <div class="inspector-title">
    <h3>{group.name || 'Untitled group'}</h3>
    <p class="status-line">
      {group.entries.length} {group.entries.length === 1 ? 'channel' : 'channels'} · {groupRangeLabel(group)}
    </p>
  </div>
</div>

{#if conflictMessage}
  <div class="danger-notice" role="alert">
    <p>{conflictMessage}</p>
    {#if hasOverlaps}
      <button class="editor-button small" type="button" {disabled} onclick={onresolveoverlaps}>
        Shift following groups
      </button>
    {/if}
  </div>
{/if}

<div class="fields">
  <label class="display-name">
    Group name
    <input
      bind:this={nameInput}
      value={group.name}
      placeholder="e.g. Sports"
      {disabled}
      oninput={(event) => oneditgroup(group.id, { name: event.currentTarget.value })}
    />
  </label>
  <label>
    Starting number
    <input
      type="number"
      min="1"
      step="1"
      inputmode="numeric"
      value={startDraft}
      aria-invalid={startError ? 'true' : undefined}
      {disabled}
      oninput={(event) => handleStartInput(event.currentTarget.value)}
      onblur={commitStartDraft}
      onkeydown={(event) => {
        if (event.key === 'Enter') {
          event.currentTarget.blur();
        }
      }}
    />
    {#if startError}
      <span class="field-error" role="status">{startError}</span>
    {/if}
  </label>
  <div class="group-order-box">
    <span class="field-caption">Group order</span>
    <div class="order-buttons">
      <button
        class="editor-button small"
        type="button"
        disabled={disabled || groupIndex === 0}
        onclick={() => onmovegroup(group.id, groupIndex - 1)}
      >Move up</button>
      <button
        class="editor-button small"
        type="button"
        disabled={disabled || groupIndex >= groupCount - 1}
        onclick={() => onmovegroup(group.id, groupIndex + 2)}
      >Move down</button>
    </div>
  </div>
</div>

<div class="group-actions">
  {#if group.entries.length > 0}
    <button
      class="editor-button small"
      type="button"
      {disabled}
      onclick={() => onselectentries(group)}
    >Select all in group ({group.entries.length})</button>
  {/if}
  <button
    class="editor-button danger small"
    type="button"
    {disabled}
    onclick={handleDelete}
  >
    {group.entries.length
      ? `Delete group (${group.entries.length})`
      : 'Delete group'}
  </button>
</div>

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
  .danger-notice {
    display: grid;
    gap: var(--space-2);
    justify-items: start;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-control);
    background: var(--color-danger-bg);
    color: var(--color-danger);
    font-size: var(--text-small);
  }
  .fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: var(--space-3);
  }
  .display-name {
    grid-column: 1 / -1;
  }
  .field-error {
    color: var(--color-danger);
    font-weight: 400;
    font-size: 0.78rem;
  }
  .group-order-box {
    display: grid;
    gap: var(--space-2);
    align-content: start;
  }
  .field-caption {
    font-size: var(--text-small);
    font-weight: var(--weight-semibold);
  }
  .order-buttons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .group-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>

<script lang="ts">
  import { tick } from 'svelte';
  import EventSchedule from './EventSchedule.svelte';
  import PoolTitles from './PoolTitles.svelte';
  import {
    api, groupRangeLabel, jsonRequest, selection, showModal, sourceWarnings,
    type EventListing, type PublishPreview, type UnpublishedGroup
  } from './editor';

  let {
    group,
    groupIndex,
    groupCount,
    conflictMessage,
    hasOverlaps,
    focusName = false,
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
    focusName?: boolean;
    disabled: boolean;
    oneditgroup: (
      groupId: string,
      changes: Partial<Pick<UnpublishedGroup, 'name' | 'start_number' | 'pool'>>
    ) => void;
    onsortgroups: () => void;
    onmovegroup: (groupId: string, targetIndex: number) => void;
    onselectentries: (group: UnpublishedGroup) => void;
    ondeletegroup: (groupId: string) => void;
    onresolveoverlaps: () => void;
  } = $props();

  let preview = $state<{ group: UnpublishedGroup; schedule: EventListing[] }>();
  let loading = $state(false);
  let failure = $state('');
  const warnings = $derived(sourceWarnings(group));

  async function previewSchedule() {
    loading = true;
    failure = '';
    const draft = selection([group]);
    try {
      const result = await api<PublishPreview>('/publish-preview', jsonRequest('POST', draft));
      if (JSON.stringify(draft) === JSON.stringify(selection([group]))) {
        preview = {
          group: result.groups[0],
          schedule: result.schedules[group.id] ?? []
        };
      } else {
        failure = 'Group changed. Preview again.';
      }
    } catch (error) {
      failure = error instanceof Error ? error.message : 'Unable to preview schedule.';
    } finally {
      loading = false;
    }
  }

  async function applySuggestedSlots(slots: number) {
    if (!group.pool) return;
    oneditgroup(group.id, { pool: { ...group.pool, slots } });
    await tick();
    void previewSchedule();
  }

  let startDraft = $derived(String(group.start_number));
  let startError = $state('');
  let slotsDraft = $derived(String(group.pool?.slots ?? 1));
  let slotsError = $state('');
  function focusNewGroup(input: HTMLInputElement) {
    if (focusName) {
      input.focus();
      input.select();
    }
  }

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

  function handleSlotsInput(value: string) {
    slotsDraft = value;
    const trimmed = value.trim();
    if (/^[1-9]\d*$/.test(trimmed)) {
      const parsed = Number.parseInt(trimmed, 10);
      if (parsed >= 1 && parsed <= 256) {
        slotsError = '';
        if (group.pool && parsed !== group.pool.slots) {
          oneditgroup(group.id, { pool: { ...group.pool, slots: parsed } });
        }
        return;
      }
    }
    slotsError = 'Enter a whole number from 1 to 256.';
  }

  function commitSlotsDraft() {
    if (slotsError && group.pool) {
      slotsDraft = String(group.pool.slots);
      slotsError = '';
    }
  }

  function handleDelete() {
    if (
      group.entries.length > 0 &&
      !window.confirm(
        `Delete "${group.name || 'Untitled group'}" and remove its ${group.entries.length} ${group.pool ? 'sources' : 'channels'} from your lineup?`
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
      {#if group.pool}
        {group.pool.slots} virtual {group.pool.slots === 1 ? 'channel' : 'channels'} · {group.entries.length} {group.entries.length === 1 ? 'source' : 'sources'}
      {:else}
        {group.entries.length} {group.entries.length === 1 ? 'channel' : 'channels'}
      {/if}
      · {groupRangeLabel(group)}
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
      {@attach focusNewGroup}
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

<div class="pool-fields">
  <div class="fields">
    <label>
      Publish group as
      <select
        {disabled}
        value={group.pool ? 'pool' : 'channels'}
        onchange={(event) => oneditgroup(group.id, {
          pool: event.currentTarget.value === 'pool'
            ? (group.inactivePool ?? { slots: 1, exclusions: '' })
            : null
        })}
      >
        <option value="channels">Individual channels</option>
        <option value="pool">Event pool</option>
      </select>
    </label>
    {#if group.pool}
      <label>
        Virtual channels
        <input
          type="number"
          min="1"
          max="256"
          step="1"
          inputmode="numeric"
          {disabled}
          value={slotsDraft}
          aria-invalid={slotsError ? 'true' : undefined}
          oninput={(event) => handleSlotsInput(event.currentTarget.value)}
          onblur={commitSlotsDraft}
          onkeydown={(event) => {
            if (event.key === 'Enter') {
              event.currentTarget.blur();
            }
          }}
        />
        {#if slotsError}
          <span class="field-error" role="status">{slotsError}</span>
        {/if}
      </label>
    {/if}
  </div>
  {#if group.pool}
    <p class="status-line">Earlier starts take priority. For ties, drag sources into priority order.</p>
    {#if warnings.size}
      <p class="warning-text">{warnings.size} source mapping {warnings.size === 1 ? 'warning' : 'warnings'}. Check the flagged rows.</p>
    {/if}
    <button type="button" class="editor-button small preview-button" disabled={disabled || loading} onclick={previewSchedule}>
      {loading ? 'Reading schedule…' : 'Preview schedule'}
    </button>
    {#if failure}<p class="field-error" role="alert">{failure}</p>{/if}
    <PoolTitles {group} {disabled}
      onchange={(exclusions) => group.pool && oneditgroup(group.id, {
        pool: { ...group.pool, exclusions }
      })}
    />
  {/if}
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

{#if preview}
  <dialog class="editor-dialog" {@attach showModal} onclose={() => preview = undefined} aria-label="Event schedule">
    <header>
      <strong>{preview.group.name} · {groupRangeLabel(preview.group)}</strong>
      <button class="editor-button small" type="button" onclick={() => preview = undefined}>Close</button>
    </header>
    <EventSchedule
      group={preview.group}
      schedule={preview.schedule}
      onapplyslots={applySuggestedSlots}
    />
  </dialog>
{/if}

<style>
  dialog {
    width: min(40rem, calc(100vw - 2rem));
    max-height: 82dvh;
  }
  dialog header {
    position: sticky;
    top: 0;
    display: flex;
    justify-content: space-between;
    align-items: center;
    background: var(--color-surface);
    padding: var(--space-3);
    border-block-end: var(--border);
  }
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
  .field-error,
  .warning-text {
    font-weight: 400;
    font-size: 0.78rem;
  }
  .field-error {
    color: var(--color-danger);
  }
  .warning-text {
    color: var(--color-notice);
  }
  .preview-button {
    justify-self: start;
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
  .pool-fields {
    display: grid;
    gap: var(--space-3);
    border-block-start: var(--border);
    padding-block-start: var(--space-3);
  }
  .group-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>

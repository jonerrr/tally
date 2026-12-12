<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import BatchInspector from './BatchInspector.svelte';
  import EntryInspector from './EntryInspector.svelte';
  import GroupInspector from './GroupInspector.svelte';
  import VirtualList from './VirtualList.svelte';
  import {
    computeDrop,
    ROW_HEIGHT,
    type DragState,
    type DropPreview,
    type GroupRange,
    type LineupListRow
  } from './lineupDrag';
  import { applyRange, type SelectionAnchor } from './selection';
  import {
    channelChanges,
    displayName,
    entryNumber,
    groupRangeLabel,
    groupSize,
    sourceWarnings,
    sourceWarningDetail,
    hideBrokenIcon,
    logoUrl,
    normalizeSearch,
    type GuideEntry,
    type InspectorTarget,
    type PublishedChannel,
    type UnpublishedEntry,
    type UnpublishedGroup
  } from './editor';

  let {
    groups,
    removed,
    target,
    overlappingIds,
    groupConflictMessages,
    disabled,
    published,
    onselect,
    oncreategroup,
    oneditgroup,
    onsortgroups,
    onresolveoverlaps,
    ondeletegroup,
    onmovegroup,
    oneditentries,
    oneditguide,
    onmoveentries,
    onnudgeentries,
    onremove,
    onrestore
  }: {
    groups: UnpublishedGroup[];
    removed: PublishedChannel[];
    target: InspectorTarget;
    overlappingIds: Set<string>;
    groupConflictMessages: Map<string, string>;
    disabled: boolean;
    published: Map<string, PublishedChannel> | null;
    onselect: (next: InspectorTarget) => void;
    oncreategroup: () => string | void;
    oneditgroup: (
      groupId: string,
      changes: Partial<Pick<UnpublishedGroup, 'name' | 'start_number' | 'pool'>>
    ) => void;
    onsortgroups: () => void;
    onresolveoverlaps: () => void;
    ondeletegroup: (groupId: string) => void;
    onmovegroup: (groupId: string, targetIndex: number) => void;
    oneditentries: (ids: string[], changes: Partial<UnpublishedEntry>) => void;
    oneditguide: (id: string, guide: GuideEntry | null) => void;
    onmoveentries: (ids: string[], targetGroupId: string, targetIndex: number) => void;
    onnudgeentries: (ids: string[], delta: -1 | 1) => void;
    onremove: (ids: string[]) => void;
    onrestore: (channels: PublishedChannel[]) => boolean;
  } = $props();

  let query = $state('');
  let anchor: SelectionAnchor | null = null;
  let listRef = $state<VirtualList<LineupListRow>>();
  let viewportEl = $state<HTMLDivElement>();
  let drag = $state<DragState | null>(null);
  let drop = $state<DropPreview | null>(null);
  let focusGroupId = $state<string>();
  let autoScrollFrame = 0;

  const checked = new SvelteSet<string>();
  const collapsedGroups = new SvelteSet<string>();

  const normalizedQuery = $derived(normalizeSearch(query));
  const filtering = $derived(normalizedQuery.length > 0);
  const canDrag = $derived(!disabled && !filtering);

  const totalChannels = $derived(groups.reduce((sum, group) => sum + groupSize(group), 0));
  const warnings = $derived(new Map(groups.flatMap((group) => group.pool ? [...sourceWarnings(group)] : [])));
  const groupWarningCounts = $derived(
    new Map(groups.filter((group) => group.pool).map((group) => [group.id, sourceWarnings(group).size]))
  );
  const allCollapsed = $derived(
    groups.length > 1 && groups.every((group) => collapsedGroups.has(group.id))
  );

  $effect(() => {
    const validGroupIds = new Set(groups.map((group) => group.id));
    const validEntryIds = new Set<string>();
    for (const group of groups) {
      for (const entry of group.entries) validEntryIds.add(entry.id);
    }
    for (const channel of removed) validEntryIds.add(channel.id);

    untrack(() => {
      for (const id of [...collapsedGroups]) {
        if (!validGroupIds.has(id)) collapsedGroups.delete(id);
      }
      for (const id of [...checked]) {
        if (!validEntryIds.has(id)) checked.delete(id);
      }
      if (anchor && !validEntryIds.has(anchor.id)) {
        anchor = null;
      }
    });
  });

  const visibleData = $derived.by(() => {
    const rows: LineupListRow[] = [];
    const visibleDraftEntries: UnpublishedEntry[] = [];
    const groupRanges: GroupRange[] = [];

    groups.forEach((group, groupIndex) => {
      const groupMatches =
        !filtering ||
        normalizeSearch(`${group.name} ${groupRangeLabel(group)}`).includes(normalizedQuery);
      const matchedEntries = group.entries
        .map((entry, entryIndex) => ({
          entry,
          entryIndex,
          number: entryNumber(group, entryIndex)
        }))
        .filter(({ entry, number }) => {
          if (!filtering || groupMatches) return true;
          return normalizeSearch(`${number} ${displayName(entry)} ${entry.category ?? ''}`).includes(
            normalizedQuery
          );
        });

      if (filtering && !groupMatches && matchedEntries.length === 0) return;

      const collapsed = !filtering && collapsedGroups.has(group.id);
      const startRow = rows.length;
      rows.push({
        kind: 'group',
        key: `group:${group.id}`,
        group,
        groupIndex,
        collapsed,
        overlapping: overlappingIds.has(group.id)
      });

      if (!collapsed) {
        if (matchedEntries.length === 0) {
          rows.push({
            kind: 'empty-group',
            key: `empty:${group.id}`,
            group,
            groupIndex
          });
        } else {
          for (const { entry, entryIndex, number } of matchedEntries) {
            visibleDraftEntries.push(entry);
            rows.push({
              kind: 'entry',
              key: `entry:${entry.id}`,
              group,
              groupIndex,
              entry,
              entryIndex,
              number
            });
          }
        }
      }
      groupRanges.push({ groupId: group.id, startRow, endRow: rows.length });
    });

    const lineupRowCount = rows.length;

    const visibleRemoved = removed.filter((row) => {
      if (!filtering) return true;
      return normalizeSearch(`${row.number} ${row.name} ${row.category ?? ''}`).includes(
        normalizedQuery
      );
    });

    if (visibleRemoved.length > 0) {
      rows.push({
        kind: 'removed-header',
        key: 'removed-header',
        count: visibleRemoved.length
      });
      for (const channel of visibleRemoved) {
        rows.push({
          kind: 'removed',
          key: `removed:${channel.id}`,
          channel
        });
      }
    }

    return { rows, visibleDraftEntries, visibleRemoved, lineupRowCount, groupRanges };
  });

  const rows = $derived(visibleData.rows);
  const visibleDraftEntries = $derived(visibleData.visibleDraftEntries);
  const visibleRemoved = $derived(visibleData.visibleRemoved);
  const selectableChannels = $derived([
    ...visibleDraftEntries.map((entry) => ({ id: entry.id })),
    ...visibleRemoved.map((channel) => ({ id: channel.id }))
  ]);

  const checkedDraft = $derived(visibleDraftEntries.filter((entry) => checked.has(entry.id)));
  const checkedDraftIds = $derived(checkedDraft.map((entry) => entry.id));
  const checkedRemoved = $derived(visibleRemoved.filter((channel) => checked.has(channel.id)));
  const checkedCount = $derived(checkedDraft.length + checkedRemoved.length);
  const showBatchEditor = $derived(checkedCount > 1 || checkedRemoved.length > 0);

  const activeEntryContext = $derived.by(() => {
    const entryId =
      checkedDraft.length === 1 && checkedRemoved.length === 0
        ? checkedDraft[0].id
        : target?.kind === 'entry'
          ? target.id
          : null;
    if (!entryId) return null;
    for (let groupIndex = 0; groupIndex < groups.length; groupIndex += 1) {
      const group = groups[groupIndex];
      const entryIndex = group.entries.findIndex((entry) => entry.id === entryId);
      if (entryIndex >= 0) {
        return { group, groupIndex, entry: group.entries[entryIndex], entryIndex };
      }
    }
    return null;
  });

  const activeGroupContext = $derived.by(() => {
    if (showBatchEditor || target?.kind !== 'group') return null;
    const groupIndex = groups.findIndex((group) => group.id === target.id);
    if (groupIndex < 0) return null;
    return { group: groups[groupIndex], groupIndex };
  });

  function clearBatch() {
    anchor = null;
    checked.clear();
  }

  function effectiveAnchor(): SelectionAnchor | null {
    if (anchor && selectableChannels.some((row) => row.id === anchor!.id)) return anchor;
    if (target?.kind === 'entry' && visibleDraftEntries.some((row) => row.id === target.id)) {
      return { id: target.id, base: new Set(checked), mode: 'add' };
    }
    return null;
  }

  function syncSingleSelection() {
    const remainingDraft = visibleDraftEntries.filter((row) => checked.has(row.id));
    const remainingRemoved = visibleRemoved.filter((row) => checked.has(row.id));
    if (remainingDraft.length === 1 && remainingRemoved.length === 0) {
      const only = remainingDraft[0].id;
      onselect({ kind: 'entry', id: only });
      checked.clear();
      anchor = { id: only, base: new Set(), mode: 'add' };
    }
  }

  function handleDraftCheckboxClick(
    id: string,
    event: MouseEvent & { currentTarget: HTMLInputElement }
  ) {
    event.stopPropagation();
    if (disabled) return;
    if (event.shiftKey) {
      const current = effectiveAnchor();
      if (current && applyRange(checked, selectableChannels, id, current)) {
        anchor = current;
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

  function handleDraftRowClick(id: string, event: MouseEvent) {
    if (event.shiftKey) {
      if (disabled) return;
      const current = effectiveAnchor();
      if (current && applyRange(checked, selectableChannels, id, current)) {
        anchor = current;
        syncSingleSelection();
        return;
      }
    } else if (event.metaKey || event.ctrlKey) {
      if (disabled) return;
      if (checkedCount === 0) {
        if (target?.kind === 'entry' && target.id === id) {
          onselect(null);
          anchor = null;
        } else if (
          target?.kind === 'entry' &&
          visibleDraftEntries.some((row) => row.id === target.id)
        ) {
          checked.add(target.id);
          checked.add(id);
          anchor = { id, base: new Set(checked), mode: 'add' };
        } else {
          checked.add(id);
          anchor = { id, base: new Set(checked), mode: 'add' };
          onselect({ kind: 'entry', id });
        }
      } else {
        const enable = !checked.has(id);
        if (enable) checked.add(id);
        else checked.delete(id);
        anchor = { id, base: new Set(checked), mode: enable ? 'add' : 'remove' };
        syncSingleSelection();
      }
      return;
    }

    checked.clear();
    anchor = { id, base: new Set(), mode: 'add' };
    onselect({ kind: 'entry', id });
  }

  function handleGroupClick(groupId: string) {
    clearBatch();
    onselect({ kind: 'group', id: groupId });
  }

  function toggleGroupCollapse(groupId: string, event: MouseEvent) {
    event.stopPropagation();
    if (collapsedGroups.has(groupId)) {
      collapsedGroups.delete(groupId);
      return;
    }
    collapsedGroups.add(groupId);
    const group = groups.find((candidate) => candidate.id === groupId);
    if (group) {
      for (const entry of group.entries) {
        checked.delete(entry.id);
        if (anchor?.id === entry.id) anchor = null;
      }
    }
  }

  function toggleAllCollapsed() {
    if (allCollapsed) {
      collapsedGroups.clear();
      return;
    }
    for (const group of groups) {
      collapsedGroups.add(group.id);
    }
    clearBatch();
  }

  function handleRemovedClick(id: string, event: MouseEvent & { currentTarget: HTMLInputElement }) {
    if (event.shiftKey) {
      const current = effectiveAnchor();
      if (current && applyRange(checked, selectableChannels, id, current)) {
        anchor = current;
        event.currentTarget.checked = checked.has(id);
        syncSingleSelection();
        return;
      }
    }
    const enable = !checked.has(id);
    if (enable) checked.add(id);
    else checked.delete(id);
    anchor = { id, base: new Set(checked), mode: enable ? 'add' : 'remove' };
    event.currentTarget.checked = checked.has(id);
    syncSingleSelection();
  }

  function checkVisible(enabled: boolean) {
    anchor = null;
    checked.clear();
    if (enabled) {
      for (const row of selectableChannels) checked.add(row.id);
      if (visibleDraftEntries.length === 1 && visibleRemoved.length === 0) {
        onselect({ kind: 'entry', id: visibleDraftEntries[0].id });
      }
    }
  }

  function selectGroupEntries(group: UnpublishedGroup) {
    if (!group.entries.length) return;
    collapsedGroups.delete(group.id);
    checked.clear();
    if (group.entries.length === 1) {
      onselect({ kind: 'entry', id: group.entries[0].id });
      return;
    }
    for (const entry of group.entries) checked.add(entry.id);
    anchor = { id: group.entries[0].id, base: new Set(checked), mode: 'add' };
  }

  function removeSelectedDraft() {
    const ids = checkedDraftIds;
    if (!ids.length) return;
    onremove(ids);
    for (const id of ids) checked.delete(id);
    anchor = null;
  }

  function restoreSelectedRemoved() {
    const items = checkedRemoved;
    if (!items.length || !onrestore(items)) return;
    for (const item of items) checked.delete(item.id);
    anchor = null;
  }

  export async function scrollToTarget(next: InspectorTarget) {
    if (!next) return;
    if (next.kind === 'entry') {
      const parent = groups.find((group) => group.entries.some((entry) => entry.id === next.id));
      if (parent) collapsedGroups.delete(parent.id);
    } else {
      collapsedGroups.delete(next.id);
    }
    await tick();
    const index = rows.findIndex((row) =>
      next.kind === 'group'
        ? row.kind === 'group' && row.group.id === next.id
        : row.kind === 'entry' && row.entry.id === next.id
    );
    if (index >= 0) listRef?.scrollToIndex(index);
  }

  async function handleCreateGroup() {
    const createdId = oncreategroup();
    if (typeof createdId === 'string') {
      focusGroupId = createdId;
      await scrollToTarget({ kind: 'group', id: createdId });
      focusGroupId = undefined;
    }
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && drag) {
      event.preventDefault();
      stopAutoScroll();
      drag = null;
      drop = null;
      return;
    }
    if (event.key !== 'Escape' || !checkedCount) return;
    if (
      event.target instanceof HTMLElement &&
      event.target.closest('dialog, input:not([type="checkbox"]), select, textarea')
    ) {
      return;
    }
    event.preventDefault();
    clearBatch();
  }

  function computeCurrentDrop(clientY: number, currentDrag: DragState): DropPreview | null {
    if (!viewportEl) return null;
    const rect = viewportEl.getBoundingClientRect();
    return computeDrop(
      clientY,
      rect.top,
      viewportEl.scrollTop,
      currentDrag,
      rows,
      groups,
      visibleData.lineupRowCount,
      visibleData.groupRanges
    );
  }

  function startEntryDrag(entry: UnpublishedEntry, event: PointerEvent) {
    if (!canDrag || event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    const draggingChecked = checkedDraft.some((item) => item.id === entry.id);
    const entryIds = draggingChecked ? checkedDraftIds : [entry.id];
    const label = entryIds.length === 1 ? displayName(entry) : `${entryIds.length} channels`;
    drag = {
      mode: 'entry',
      entryIds,
      label,
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      clientX: event.clientX,
      clientY: event.clientY,
      active: false
    };
  }

  function startGroupDrag(group: UnpublishedGroup, event: PointerEvent) {
    if (!canDrag || event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    drag = {
      mode: 'group',
      groupId: group.id,
      label: group.name,
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      clientX: event.clientX,
      clientY: event.clientY,
      active: false
    };
  }

  function stopAutoScroll() {
    if (autoScrollFrame) {
      cancelAnimationFrame(autoScrollFrame);
      autoScrollFrame = 0;
    }
  }

  function tickAutoScroll() {
    autoScrollFrame = 0;
    if (!drag?.active || !viewportEl) return;
    const rect = viewportEl.getBoundingClientRect();
    const edge = 48;
    let delta = 0;
    if (drag.clientY < rect.top + edge) {
      delta = -Math.ceil(((rect.top + edge - drag.clientY) / edge) * 14);
    } else if (drag.clientY > rect.bottom - edge) {
      delta = Math.ceil(((drag.clientY - (rect.bottom - edge)) / edge) * 14);
    }
    if (delta !== 0) {
      viewportEl.scrollTop += delta;
      drop = computeCurrentDrop(drag.clientY, drag);
      autoScrollFrame = requestAnimationFrame(tickAutoScroll);
    }
  }

  function handleWindowPointerMove(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.pointerId) return;
    const distance = Math.hypot(event.clientX - drag.startX, event.clientY - drag.startY);
    const active = drag.active || distance > 4;
    drag = {
      ...drag,
      clientX: event.clientX,
      clientY: event.clientY,
      active
    };
    if (active) {
      drop = computeCurrentDrop(event.clientY, drag);
      if (!autoScrollFrame) {
        autoScrollFrame = requestAnimationFrame(tickAutoScroll);
      }
    }
  }

  function finishDrag(commit: boolean, pointerId?: number) {
    if (!drag || (pointerId !== undefined && pointerId !== drag.pointerId)) return;
    stopAutoScroll();
    const currentDrag = drag;
    const currentDrop = drop;
    drag = null;
    drop = null;
    if (!commit || !currentDrag.active || !currentDrop) return;
    if (currentDrag.mode === 'entry' && currentDrop.mode === 'entry') {
      onmoveentries(currentDrag.entryIds, currentDrop.groupId, currentDrop.insertIndex);
      collapsedGroups.delete(currentDrop.groupId);
    } else if (currentDrag.mode === 'group' && currentDrop.mode === 'group') {
      onmovegroup(currentDrag.groupId, currentDrop.targetIndex);
    }
  }

  onDestroy(stopAutoScroll);

  function rowStatus(row: UnpublishedEntry): 'live' | 'new' | 'edited' {
    if (!published) return 'new';
    const current = published.get(row.id);
    if (!current) return 'new';
    return channelChanges(row, current).length > 0 ? 'edited' : 'live';
  }

  function statusSummary(row: UnpublishedEntry) {
    if (!published) return 'New · not yet published to Plex';
    const current = published.get(row.id);
    if (!current) return 'New · will be added on publish';
    const fields = channelChanges(row, current);
    if (!fields.length) return 'Live on Plex';
    const details = fields.map((field) => {
      if (field === 'Number' && current.number !== row.number) {
        return `Number (${current.number} → ${row.number})`;
      }
      if (field === 'Name') {
        return `Name (${current.name} → ${displayName(row)})`;
      }
      return field;
    });
    return `Edited: ${details.join(', ')}`;
  }

  function isBeingDragged(row: LineupListRow): boolean {
    if (!drag?.active) return false;
    if (drag.mode === 'group') {
      if (row.kind === 'group' || row.kind === 'empty-group' || row.kind === 'entry') {
        return row.group.id === drag.groupId;
      }
      return false;
    }
    return row.kind === 'entry' && drag.entryIds.includes(row.entry.id);
  }
</script>

{#snippet gripIcon()}
  <svg class="grip-icon" width="10" height="14" viewBox="0 0 10 14" aria-hidden="true">
    <circle cx="3" cy="2.5" r="1.2" fill="currentColor" />
    <circle cx="7" cy="2.5" r="1.2" fill="currentColor" />
    <circle cx="3" cy="7" r="1.2" fill="currentColor" />
    <circle cx="7" cy="7" r="1.2" fill="currentColor" />
    <circle cx="3" cy="11.5" r="1.2" fill="currentColor" />
    <circle cx="7" cy="11.5" r="1.2" fill="currentColor" />
  </svg>
{/snippet}

<svelte:window
  onkeydown={handleWindowKeydown}
  onpointermove={handleWindowPointerMove}
  onpointerup={(event) => finishDrag(true, event.pointerId)}
  onpointercancel={(event) => finishDrag(false, event.pointerId)}
  onblur={() => finishDrag(false)}
/>

<section class="editor-panel lineup" aria-labelledby="lineup-heading">
  <div class="panel-heading">
    <div>
      <h2 id="lineup-heading">Your lineup</h2>
    </div>
    <div class="heading-actions">
      <span class="count">
        {totalChannels} {totalChannels === 1 ? 'channel' : 'channels'}{removed.length ? ` · ${removed.length} removing` : ''}
      </span>
      {#if groups.length > 1 && !filtering}
        <button class="editor-button small" type="button" {disabled} onclick={toggleAllCollapsed}>
          {allCollapsed ? 'Expand all' : 'Collapse all'}
        </button>
      {/if}
      <button class="editor-button small" type="button" {disabled} onclick={handleCreateGroup}>
        + New group
      </button>
    </div>
  </div>
  {#if !groups.length && !removed.length}
    <p class="panel-message muted">Add a channel from the catalog or create a group.</p>
  {:else}
    <div class="split">
      <div class="list-panel">
        {const visibleCount = $derived(selectableChannels.length)}
        <label class="panel-filters">
          Search lineup
          <input
            type="search"
            placeholder="Number, name or category"
            bind:value={
              () => query,
              (value) => {
                query = value;
                clearBatch();
              }
            }
          />
        </label>
        <div class="batch-controls">
          {const allChecked = $derived(visibleCount > 0 && checkedCount === visibleCount)}
          <label class="check-label">
            <input
              type="checkbox"
              checked={allChecked}
              indeterminate={checkedCount > 0 && !allChecked}
              disabled={disabled || visibleCount === 0}
              onchange={(event) => checkVisible(event.currentTarget.checked)}
            />
            Select visible
          </label>
          <div class={['selection-summary', { unselected: checkedCount === 0 }]} aria-hidden={checkedCount === 0}>
            <span class="muted" role={checkedCount > 0 ? 'status' : undefined}>{checkedCount} selected</span>
            <button
              class="editor-button small"
              type="button"
              disabled={disabled || checkedCount === 0}
              tabindex={checkedCount > 0 ? undefined : -1}
              onclick={clearBatch}
            >Clear</button>
          </div>
        </div>
        {#if !rows.length}
          <p class="panel-message muted">No channels match.</p>
        {:else}
          <VirtualList
            bind:this={listRef}
            bind:viewportEl
            items={rows}
            itemHeight={ROW_HEIGHT}
            getKey={(item) => item.key}
            class="rows-scroll"
            role="list"
            ariaLabel="Lineup channels and groups"
          >
            {#snippet row(item)}
              {const draggingRow = $derived(isBeingDragged(item))}
              {#if item.kind === 'group'}
                {const isSelected = $derived(!showBatchEditor && target?.kind === 'group' && target.id === item.group.id)}
                {const isDropTarget = $derived(drag?.active && drop?.mode === 'entry' && drop.highlightGroupId === item.group.id)}
                <div
                  role="listitem"
                  class={[
                    'group-row',
                    {
                      selected: isSelected,
                      overlapping: item.overlapping,
                      dragging: draggingRow,
                      'drop-target': isDropTarget
                    }
                  ]}
                >
                  <button
                    class="drag-handle"
                    type="button"
                    tabindex={-1}
                    disabled={!canDrag}
                    title={filtering ? 'Clear search to reorder' : `Drag group ${item.group.name}`}
                    aria-label={`Reorder group ${item.group.name}`}
                    onpointerdown={(event) => startGroupDrag(item.group, event)}
                  >
                    {@render gripIcon()}
                  </button>
                  <button
                    class="collapse-btn"
                    type="button"
                    aria-expanded={!item.collapsed}
                    aria-label={`${item.collapsed ? 'Expand' : 'Collapse'} ${item.group.name}`}
                    onclick={(event) => toggleGroupCollapse(item.group.id, event)}
                  >{item.collapsed ? '▸' : '▾'}</button>
                  <button
                    class="group-select"
                    type="button"
                    aria-pressed={isSelected}
                    onclick={() => handleGroupClick(item.group.id)}
                  >
                    <span class="group-title" title={item.group.name}>{item.group.name || 'Untitled group'}</span>
                    <span class="group-meta">
                      {#if item.overlapping}
                        <span class="badge overlap">Overlap</span>
                      {/if}
                      {#if item.collapsed && (groupWarningCounts.get(item.group.id) ?? 0) > 0}
                        {const count = $derived(groupWarningCounts.get(item.group.id) ?? 0)}
                        <span class="badge warning">{count} {count === 1 ? 'warning' : 'warnings'}</span>
                      {/if}
                      <span class="range-pill">{groupRangeLabel(item.group)}</span>
                      <span class="group-count">{item.group.pool ? `Pool · ${item.group.entries.length} ${item.group.entries.length === 1 ? 'source' : 'sources'}` : item.group.entries.length}</span>
                    </span>
                  </button>
                </div>
              {:else if item.kind === 'empty-group'}
                {const isDropTarget = $derived(drag?.active && drop?.mode === 'entry' && drop.highlightGroupId === item.group.id)}
                <div
                  role="listitem"
                  class={['empty-group-row', { dragging: draggingRow, 'drop-target': isDropTarget }]}
                >
                  <span>{item.group.pool ? 'Drop event sources here or add from the catalog' : 'Drop channels here or add from the catalog'}</span>
                </div>
              {:else if item.kind === 'entry'}
                {const isChecked = $derived(checked.has(item.entry.id))}
                {const isSelected = $derived(showBatchEditor ? isChecked : activeEntryContext?.entry.id === item.entry.id)}
                {const name = $derived(displayName(item.entry))}
                {const status = $derived(rowStatus(item.entry))}
                <div
                  role="listitem"
                  class={['lineup-row', { selected: isSelected, dragging: draggingRow }]}
                >
                  <button
                    class="drag-handle"
                    type="button"
                    tabindex={-1}
                    disabled={!canDrag}
                    title={filtering ? 'Clear search to reorder' : `Drag ${name}`}
                    aria-label={`Reorder ${name}`}
                    onpointerdown={(event) => startEntryDrag(item.entry, event)}
                  >
                    {@render gripIcon()}
                  </button>
                  <input
                    class="row-check"
                    type="checkbox"
                    checked={isChecked}
                    {disabled}
                    aria-label={`Select ${name}`}
                    onclick={(event) => handleDraftCheckboxClick(item.entry.id, event)}
                  />
                  <button
                    class="channel-row"
                    type="button"
                    aria-pressed={isSelected}
                    onclick={(event) => handleDraftRowClick(item.entry.id, event)}
                  >
                    <span class="number" title={item.group.pool ? 'Source priority' : 'Channel number'}>{item.number}</span>
                    {#if item.entry.has_logo}
                      <img
                        class="channel-icon"
                        src={logoUrl(item.entry.id)}
                        alt=""
                        loading="lazy"
                        width="24"
                        height="24"
                        onerror={hideBrokenIcon}
                      />
                    {/if}
                    <span class="row-text">
                      <strong title={name}>{name}</strong>
                      {#if item.entry.category}<small>{item.entry.category}</small>{/if}
                    </span>
                    {#if !item.entry.available}
                      <span class="badge missing">Missing</span>
                    {:else if item.group.pool}
                      {#if warnings.has(item.entry.id)}
                        <span class="badge warning">{warnings.get(item.entry.id)}</span>
                      {/if}
                    {:else if status === 'live'}
                      <span class="live-dot" title="Live on Plex" aria-label="Live on Plex"></span>
                    {:else if status === 'new'}
                      <span class="badge new">New</span>
                    {:else}
                      <span class="badge edited">Edited</span>
                    {/if}
                  </button>
                </div>
              {:else if item.kind === 'removed-header'}
                <div role="listitem" class="removed-header-row">
                  <h3>Removing from Plex ({item.count})</h3>
                </div>
              {:else if item.kind === 'removed'}
                <div role="listitem" class="removed-row batch-row">
                  <input
                    class="row-hit"
                    type="checkbox"
                    aria-label={`Select removed channel ${item.channel.name}`}
                    checked={checked.has(item.channel.id)}
                    {disabled}
                    onclick={(event) => handleRemovedClick(item.channel.id, event)}
                  />
                  <span class="number">{item.channel.number}</span>
                  {#if item.channel.has_logo}
                    <img
                      class="channel-icon"
                      src={logoUrl(item.channel.id)}
                      alt=""
                      loading="lazy"
                      width="24"
                      height="24"
                      onerror={hideBrokenIcon}
                    />
                  {/if}
                  <span class="row-text">
                    <strong title={item.channel.name}>{item.channel.name}</strong>
                    {#if item.channel.category}<small>{item.channel.category}</small>{/if}
                  </span>
                  <button
                    class="editor-button small restore-btn"
                    type="button"
                    {disabled}
                    onclick={() => {
                      if (onrestore([item.channel])) {
                        checked.delete(item.channel.id);
                        if (anchor?.id === item.channel.id) anchor = null;
                      }
                    }}
                  >Restore</button>
                </div>
              {/if}
            {/snippet}

            {#snippet overlay()}
              {#if drag?.active && drop && drop.indicatorY !== null}
                <div class="drop-indicator" style:top="{drop.indicatorY}px"></div>
              {/if}
            {/snippet}
          </VirtualList>
        {/if}
      </div>

      <div class="channel-form">
        {#if showBatchEditor}
          <BatchInspector
            {groups}
            {checkedDraft}
            {checkedRemoved}
            {disabled}
            onclear={clearBatch}
            onmovetogroup={(ids, targetGroupId) => {
              const dest = groups.find((group) => group.id === targetGroupId);
              if (!dest) return;
              onmoveentries(ids, targetGroupId, dest.entries.length);
              collapsedGroups.delete(targetGroupId);
            }}
            {onnudgeentries}
            {oneditentries}
            onremovedraft={removeSelectedDraft}
            onrestoreremoved={restoreSelectedRemoved}
          />
        {:else if activeGroupContext}
          {const activeGroup = $derived(activeGroupContext.group)}
          {#key activeGroup.id}
            <GroupInspector
              group={activeGroup}
              groupIndex={activeGroupContext.groupIndex}
              groupCount={groups.length}
              conflictMessage={groupConflictMessages.get(activeGroup.id) ?? null}
              hasOverlaps={overlappingIds.size > 0}
              focusName={focusGroupId === activeGroup.id}
              {disabled}
              {oneditgroup}
              onsortgroups={() => {
                onsortgroups();
                void scrollToTarget({ kind: 'group', id: activeGroup.id });
              }}
              {onmovegroup}
              onselectentries={selectGroupEntries}
              {ondeletegroup}
              {onresolveoverlaps}
            />
          {/key}
        {:else if activeEntryContext}
          {const activeEntry = $derived(activeEntryContext.entry)}
          {const activeGroup = $derived(activeEntryContext.group)}
          <EntryInspector
            entry={activeEntry}
            group={activeGroup}
            entryIndex={activeEntryContext.entryIndex}
            {groups}
            status={rowStatus(activeEntry)}
            statusSummary={statusSummary(activeEntry)}
            poolWarning={sourceWarningDetail(activeGroup, activeEntry.id)}
            {disabled}
            onmovetogroup={(targetGroupId) => {
              const dest = groups.find((group) => group.id === targetGroupId);
              if (!dest) return;
              onmoveentries([activeEntry.id], targetGroupId, dest.entries.length);
              collapsedGroups.delete(targetGroupId);
            }}
            oneditentry={(changes) => oneditentries([activeEntry.id], changes)}
            oneditguide={(guide) => oneditguide(activeEntry.id, guide)}
            onnudge={(delta) => onnudgeentries([activeEntry.id], delta)}
            onremove={() => {
              const id = activeEntry.id;
              onremove([id]);
              checked.delete(id);
              if (anchor?.id === id) anchor = null;
            }}
          />
        {:else}
          <p class="muted">Select a group or channel to reorder, rename, or configure its guide match.</p>
        {/if}
      </div>
    </div>
  {/if}
</section>

{#if drag?.active}
  <div class="drag-pill" style:left="{drag.clientX + 14}px" style:top="{drag.clientY + 14}px">
    {drag.label}
  </div>
{/if}

<style>
  .lineup {
    display: flex;
    flex-direction: column;
    min-height: 0;
    container-type: inline-size;
  }
  .heading-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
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
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding: 0 var(--space-3) var(--space-2);
  }
  .selection-summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-small);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .selection-summary.unselected {
    visibility: hidden;
  }
  .check-label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    white-space: nowrap;
  }
  .lineup :global(.rows-scroll) {
    flex: 1;
    min-height: 0;
    max-height: 22rem;
    scrollbar-gutter: stable;
    user-select: none;
  }
  .drag-handle {
    flex: none;
    display: grid;
    place-items: center;
    width: 1.75rem;
    height: 100%;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--color-muted);
    cursor: grab;
    touch-action: none;
  }
  .drag-handle:hover:not(:disabled) {
    color: var(--color-text);
  }
  .drag-handle:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .group-row {
    display: flex;
    align-items: center;
    height: 100%;
    border-block-start: var(--border);
    background: var(--color-page);
  }
  .group-row.selected {
    background: var(--color-selected);
    box-shadow: inset 3px 0 0 var(--color-accent);
  }
  .group-row.overlapping {
    box-shadow: inset 3px 0 0 var(--color-danger);
  }
  .collapse-btn {
    flex: none;
    display: grid;
    place-items: center;
    width: 1.75rem;
    height: 100%;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--color-muted);
    cursor: pointer;
  }
  .collapse-btn:hover {
    color: var(--color-text);
  }
  .group-select {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-width: 0;
    height: 100%;
    padding: 0 var(--space-3) 0 var(--space-2);
    border: 0;
    background: transparent;
    color: var(--color-text);
    font-weight: var(--weight-semibold);
    text-align: start;
    cursor: pointer;
  }
  .group-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .group-meta {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-small);
    font-variant-numeric: tabular-nums;
  }
  .range-pill {
    font-family: var(--font-mono);
    color: var(--color-accent);
  }
  .group-count {
    color: var(--color-muted);
    font-weight: 400;
  }
  .empty-group-row {
    display: flex;
    align-items: center;
    height: 100%;
    padding: 0 var(--space-3) 0 3.75rem;
    border-block-start: var(--border);
    color: var(--color-muted);
    font-size: var(--text-small);
    background: var(--color-surface);
  }
  .lineup-row {
    display: flex;
    align-items: center;
    height: 100%;
    border-block-start: var(--border);
    background: var(--color-surface);
  }
  .lineup-row:has(.channel-row:hover) {
    background: color-mix(in oklab, var(--color-selected) 55%, var(--color-surface));
  }
  .lineup-row.selected {
    background: var(--color-selected);
    box-shadow: inset 3px 0 0 var(--color-accent);
  }
  .row-check {
    flex: none;
    margin: 0 var(--space-2) 0 0;
    accent-color: var(--color-primary);
    cursor: pointer;
  }
  .dragging {
    opacity: 0.4;
  }
  .drop-target {
    background: color-mix(in oklab, var(--color-accent) 16%, var(--color-surface));
    outline: 2px dashed var(--color-accent);
    outline-offset: -2px;
  }
  .drop-indicator {
    position: absolute;
    inset-inline: var(--space-2);
    height: 2px;
    margin-top: -1px;
    background: var(--color-accent);
    pointer-events: none;
    z-index: 3;
  }
  .drop-indicator::before,
  .drop-indicator::after {
    content: '';
    position: absolute;
    top: -3px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--color-accent);
  }
  .drop-indicator::before {
    left: 0;
  }
  .drop-indicator::after {
    right: 0;
  }
  .drag-pill {
    position: fixed;
    z-index: 60;
    pointer-events: none;
    padding: 0.3rem 0.65rem;
    border: var(--border);
    border-radius: 999px;
    background: var(--color-surface);
    color: var(--color-text);
    font-size: var(--text-small);
    font-weight: var(--weight-semibold);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.25);
  }
  .channel-row {
    flex: 1;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    height: 100%;
    padding: 0 var(--space-3) 0 0;
    border: 0;
    background: transparent;
    color: var(--color-text);
    text-align: start;
    cursor: pointer;
  }
  .channel-row:focus-visible,
  .group-select:focus-visible {
    outline-offset: -2px;
  }
  .row-text {
    flex: 1;
    min-width: 0;
    display: grid;
  }
  .row-text strong,
  .row-text small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row-text small {
    color: var(--color-muted);
    font-size: 0.78rem;
  }
  .number {
    flex: none;
    min-width: 2.3rem;
    text-align: end;
    white-space: nowrap;
    font-size: var(--text-small);
    font-variant-numeric: tabular-nums;
    color: var(--color-muted);
  }
  .lineup-row.selected .number {
    color: var(--color-text);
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
  .badge.new {
    background: var(--color-live-bg);
    color: var(--color-live);
  }
  .badge.edited {
    background: var(--color-selected);
    color: var(--color-accent);
  }
  .badge.overlap,
  .badge.missing {
    background: var(--color-danger-bg);
    color: var(--color-danger);
  }
  .badge.warning {
    background: var(--color-notice-bg);
    color: var(--color-notice);
  }
  .removed-header-row {
    display: flex;
    align-items: center;
    height: 100%;
    padding: 0 var(--space-3);
    border-block-start: var(--border);
    background: color-mix(in oklab, var(--color-danger-bg) 40%, var(--color-surface));
  }
  .removed-header-row h3 {
    font-size: 0.78rem;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--color-danger);
  }
  .removed-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 100%;
    padding: 0 var(--space-3);
    border-block-start: var(--border);
    background: color-mix(in oklab, var(--color-danger-bg) 40%, var(--color-surface));
  }
  .removed-row .number,
  .removed-row strong {
    text-decoration: line-through;
    color: var(--color-muted);
  }
  .restore-btn {
    position: relative;
    z-index: 1;
    flex: none;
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
  @container (inline-size < 36rem) {
    .split {
      grid-template-rows: min(35dvh, 22rem) minmax(0, 1fr);
    }
  }
  @container (inline-size >= 36rem) {
    .split {
      grid-template-columns: minmax(0, 0.9fr) minmax(0, 1.1fr);
    }
    .channel-form {
      border-block-start: 0;
      border-inline-start: var(--border);
    }
  }
  @media (width >= 65rem) {
    .lineup {
      height: 100%;
    }
    .lineup :global(.rows-scroll) {
      max-height: none;
    }
    .channel-form {
      overflow-y: auto;
      scrollbar-gutter: stable;
    }
  }
</style>

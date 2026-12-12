<script lang="ts">
  import { onMount } from 'svelte';
  import { sourceWarnings, peakSlots, type EventListing, type UnpublishedGroup } from './editor';

  let {
    group,
    schedule,
    onapplyslots
  }: {
    group: UnpublishedGroup;
    schedule: EventListing[];
    onapplyslots?: (slots: number) => void;
  } = $props();
  const names = $derived(new Map(group.entries.map((row) => [row.id, row.name])));
  const warnings = $derived(sourceWarnings(group));
  const date = new Intl.DateTimeFormat(undefined, { dateStyle: 'full' });
  const time = new Intl.DateTimeFormat(undefined, { timeStyle: 'short' });
  const zone = time.resolvedOptions().timeZone;
  let now = $state(Date.now() / 1000);
  let filter = $state('All');
  let limit = $state(50);
  onMount(() => {
    const timer = setInterval(() => now = Date.now() / 1000, 15000);
    return () => clearInterval(timer);
  });

  const events = $derived(schedule.filter((row) => row.stop > now));
  const peak = $derived(peakSlots(events));
  const hasSourceConflicts = $derived(events.some((row) => row.source_conflict));
  const lists = $derived({
    All: events,
    Live: events.filter((row) => row.number && row.start <= now),
    Upcoming: events.filter((row) => row.number && row.start > now),
    Skipped: events.filter((row) => !row.number)
  });
  const visible = $derived(lists[filter as keyof typeof lists]);
  const days = $derived(Object.entries(Object.groupBy(visible.slice(0, limit), (row) => date.format(row.start * 1000))));
</script>

<div class="schedule">
  <div class="filters" role="group" aria-label="Filter schedule">
    {#each Object.entries(lists) as [label, rows] (label)}
      <button type="button" class="editor-button small" aria-pressed={label === filter}
        onclick={() => { filter = label; limit = 50; }}>{label} {rows.length}</button>
    {/each}
  </div>
  <p class="muted">{zone} · {group.pool?.slots} virtual {group.pool?.slots === 1 ? 'channel' : 'channels'} · {group.entries.length} {group.entries.length === 1 ? 'source' : 'sources'}</p>
  {#if warnings.size}
    <details class="warning-box">
      <summary>{warnings.size} source mapping {warnings.size === 1 ? 'warning' : 'warnings'}</summary>
      {#each [...warnings] as [id, warning] (id)}
        <p>{names.get(id)} · {warning}</p>
      {/each}
    </details>
  {/if}
  {#if group.pool && peak > group.pool.slots}
    <div class="capacity-row">
      <p class="notice">
        {peak > 256 ? 'Peak demand exceeds the 256-channel limit.' : `Increase to ${peak} channels to cover peak demand.`}
      </p>
      {#if onapplyslots && peak <= 256}
        <button type="button" class="editor-button small" onclick={() => onapplyslots(peak)}>
          Use {peak} virtual channels
        </button>
      {/if}
    </div>
  {/if}
  {#if hasSourceConflicts}
    <p class="notice">Some overlapping listings share one source and cannot play together.</p>
  {/if}
  {#if !events.length}
    <p>No current or upcoming listings. Check the guide mappings and exclusions.</p>
  {:else if !visible.length}
    <p>No events in this filter.</p>
  {/if}
  {#each days as [day, rows] (day)}
    <h4>{day}</h4>
    {#each rows ?? [] as row, index (index)}
      <div class={['event', { live: !!row.number && row.start <= now }]}>
        <strong>{row.number ?? '—'}</strong>
        <div>
          {#if row.number && row.start <= now}<strong>Live ·&nbsp;</strong>{/if}{row.title}
          <small>{time.formatRange(row.start * 1000, row.stop * 1000)} · {names.get(row.source)}</small>
          {#if !row.number}<small class="notice">Skipped · {row.source_conflict ? 'source already in use' : 'pool full'}</small>{/if}
        </div>
      </div>
    {/each}
  {/each}
  {#if visible.length > limit}
    <button type="button" class="editor-button small show-more" onclick={() => limit += 50}>Show more ({visible.length - limit} remaining)</button>
  {/if}
</div>

<style>
  .schedule {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-3);
    font-size: var(--text-small);
    overflow-wrap: anywhere;
  }
  .filters { display: flex; flex-wrap: wrap; gap: var(--space-2); }
  [aria-pressed="true"] { color: var(--color-accent); border-color: currentColor; }
  .warning-box {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-control);
    background: var(--color-notice-bg);
    color: var(--color-notice);
  }
  .capacity-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .event {
    display: grid;
    grid-template-columns: 3.5rem 1fr;
    gap: var(--space-2);
    padding: var(--space-2);
    border-block-start: var(--border);
  }
  .event > strong {
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
  }
  .live { background: var(--color-live-bg); color: var(--color-live); }
  small { display: block; color: var(--color-muted); }
  .notice { color: var(--color-notice); }
  .show-more { justify-self: start; }
  summary { cursor: pointer; }
  h4 { margin: var(--space-2) 0 0; }
</style>

<script lang="ts">
  import { onDestroy } from 'svelte';
  import { debouncedRequest, guideLabels, type UnpublishedChannel, type GuideEntry } from './editor';

  let { channel, onchange, disabled }:
    { channel: UnpublishedChannel; onchange: (guide: GuideEntry | null) => void; disabled: boolean } = $props();

  let query = $state('');
  let choices = $state<GuideEntry[]>([]);
  let loading = $state(false);
  let error = $state('');

  const fetcher = debouncedRequest<GuideEntry[]>(
    (data) => { choices = data; },
    (message) => { error = message; },
    () => { loading = false; }
  );

  function searchEntries(value: string) {
    query = value;
    fetcher.cancel();
    const search = value.trim();
    choices = [];
    error = '';
    loading = search.length > 0;
    if (!search) return;
    const params = new URLSearchParams({ q: search });
    fetcher.run(`/guide-entries?${params}`);
  }

  onDestroy(() => fetcher.cancel());
</script>

<fieldset disabled={disabled}>
  <legend>Guide matching</legend>
  <div class="current-guide">
    <p>{channel.guide_name ?? guideLabels[channel.guide_status]}</p>
    <span class="muted">
      {channel.guide_override === null ? 'Automatic · provider ID or unique exact name' : 'Manual selection'}
    </span>
    {#if channel.guide_override !== null}
      <button class="editor-button small" type="button" onclick={() => { onchange(null); searchEntries(''); }}>
        Use automatic match
      </button>
    {/if}
  </div>
  <label>
    Find an XMLTV entry
    <input type="search" placeholder="Search by guide name or ID"
      bind:value={() => query, searchEntries} />
  </label>
  {#if loading}
    <p class="muted" role="status">Searching guide entries…</p>
  {:else if error}
    <p class="error" role="alert">{error}</p>
  {:else if choices.length}
    <ul class="guide-results" aria-label="XMLTV matches">
      {#each choices as entry (entry.id)}
        <li>
          <button type="button" onclick={() => { onchange(entry); searchEntries(''); }}>
            <strong>{entry.name || entry.id}</strong>
            <span>{entry.id}</span>
          </button>
        </li>
      {/each}
    </ul>
  {:else if query.trim()}
    <p class="muted" role="status">No guide entries match.</p>
  {/if}
</fieldset>

<style>
  fieldset {
    display: grid;
    gap: var(--space-3);
    margin: 0;
    padding: var(--space-3) 0 0;
    min-width: 0;
    border: 0;
    border-block-start: var(--border);
  }
  legend { padding-inline: 0 var(--space-2); font-weight: var(--weight-semibold); }
  .current-guide { display: grid; gap: var(--space-2); }
  .current-guide p { font-weight: var(--weight-semibold); overflow-wrap: anywhere; }
  .current-guide span, fieldset > p { font-size: var(--text-small); }
  .current-guide button { justify-self: start; }
  .guide-results {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 14rem;
    overflow: auto;
    border: var(--border);
    border-radius: var(--radius-control);
  }
  .guide-results li + li { border-block-start: var(--border); }
  .guide-results button {
    display: grid;
    gap: 0.125rem;
    width: 100%;
    min-width: 0;
    padding: var(--space-2) var(--space-3);
    border: 0;
    color: var(--color-text);
    background: var(--color-surface);
    overflow-wrap: anywhere;
    text-align: start;
    cursor: pointer;
  }
  .guide-results button:hover { background: var(--color-selected); }
  .guide-results span { font-size: var(--text-small); color: var(--color-muted); }
</style>

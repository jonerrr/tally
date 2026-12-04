<script lang="ts">
  import { beforeNavigate } from '$app/navigation';
  import { onMount, untrack } from 'svelte';
  import CatalogPanel from '#lib/CatalogPanel.svelte';
  import LineupPanel from '#lib/LineupPanel.svelte';
  import PublishDialog from '#lib/PublishDialog.svelte';
  import {
    api, channelNumberKey, computeDiff, eventSlotName,
    jsonRequest, nextNumber, publication, selection, sortedChannels,
    type CatalogChannel, type EditorState, type EventSchedules, type PublishedChannel, type PublishedLineup,
    type PublishReport, type RefreshReport, type Selection, type UnpublishedChannel
  } from '#lib/editor.ts';

  let refreshAvailable = $state(false);
  let catalogRevision = $state(0);
  let catalogReady = $state(false);
  let unpublished = $state<UnpublishedChannel[]>([]);
  let published = $state<PublishedLineup | null>(null);
  let removedCache = $state<Record<string, UnpublishedChannel>>({});
  const generatedEventNames = new Set<string>();
  let savedSelection = $state('{"channels":[]}');
  let savedDraft = $state<Selection>({ channels: [] });
  let selectedId = $state('');
  let busy = $state('Loading editor…');
  let message = $state('');
  let error = $state('');
  let review = $state<{
    channels: UnpublishedChannel[];
    selection: Selection;
    previous: PublishedLineup | null;
  } | null>(null);
  let schedules = $state<EventSchedules | null>(null);
  let schedulesLoading = $state(false);
  let scheduleRefreshTick = $state(0);

  const dirty = $derived(catalogReady && JSON.stringify(selection(unpublished)) !== savedSelection);
  const hasUnavailable = $derived(unpublished.some((channel) => !channel.available));
  const selected = $derived(new Set(unpublished.map((row) => row.id)));
  const publishedRows = $derived(published ? new Map(published.channels.map((row) => [row.id, row])) : null);
  const diff = $derived(computeDiff(unpublished, published));
  const canReview = $derived((diff.hasChanges || dirty) && (!!published || unpublished.length > 0) && !hasUnavailable);
  const reviewDiff = $derived(review ? computeDiff(review.channels, review.previous) : diff);
  const scheduleQuery = $derived.by(() => {
    const slots = [...unpublished, ...(published?.channels ?? []), ...(review?.channels ?? [])]
      .filter((row) => row.event_slot);
    if (!slots.length) return null;
    const guideIds = slots.flatMap((row) => row.guide_id ? [row.guide_id] : []);
    return JSON.stringify({ guide_ids: [...new Set(guideIds)].sort() });
  });

  $effect(() => {
    const body = scheduleQuery;
    void scheduleRefreshTick;
    if (body === null) {
      schedules = null;
      schedulesLoading = false;
      return;
    }
    const request = new AbortController();
    let inFlight = false;
    async function refresh() {
      if (inFlight || request.signal.aborted) return;
      inFlight = true;
      schedulesLoading = true;
      try {
        const data = await api<EventSchedules>('/event-schedules', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body,
          signal: request.signal
        });
        if (!request.signal.aborted) schedules = data;
      } catch {
        const previous = untrack(() => schedules);
        if (!request.signal.aborted && previous) schedules = { ...previous, stale: true };
      } finally {
        inFlight = false;
        if (!request.signal.aborted) schedulesLoading = false;
      }
    }
    void refresh();
    const timer = setInterval(() => {
      if (!document.hidden) void refresh();
    }, 30_000);
    const onVisibility = () => {
      if (!document.hidden) void refresh();
    };
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      request.abort();
      clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  });

  beforeNavigate((navigation) => {
    if (dirty && (navigation.willUnload || !window.confirm('Leave without saving your lineup changes?'))) {
      navigation.cancel();
    }
  });

  async function perform(label: string, action: () => Promise<void>) {
    busy = label;
    error = '';
    message = '';
    try {
      await action();
    } catch (failure) {
      error = failure instanceof Error ? failure.message : 'The request failed.';
    } finally {
      busy = '';
    }
  }

  function setUnpublished(
    channels: UnpublishedChannel[],
    initialChannel = channels[0]?.id ?? '',
    draft = selection(channels)
  ) {
    unpublished = channels;
    savedSelection = JSON.stringify(selection(channels));
    savedDraft = draft;
    selectedId = initialChannel;
  }

  async function loadPublished() {
    published = await api<PublishedLineup>('/lineup');
  }

  async function readEditor() {
    const state = await api<EditorState>('/editor');
    refreshAvailable = state.refresh_available;
    catalogReady = state.catalog_ready;
    generatedEventNames.clear();
    removedCache = {};
    const nextSelected = state.unpublished.some((row) => row.id === selectedId) ? selectedId : undefined;
    setUnpublished(state.unpublished, nextSelected, state.draft);
    if (state.has_publication) await loadPublished();
    else published = null;
  }

  function loadEditor() {
    return perform('Loading editor…', readEditor);
  }

  function refreshSources() {
    return perform('Refreshing source data…', async () => {
      const report = await api<RefreshReport>('/refresh', { method: 'POST' });
      await readEditor();
      if (report.catalog_updated || report.guide_updated) catalogRevision += 1;
      if (report.guide_updated !== null) scheduleRefreshTick += 1;
      const catalog = report.catalog_updated ? 'Stream catalog refreshed.' : 'Stream catalog refresh failed.';
      const guide = report.guide_updated === null ? '' : report.guide_updated ? ' Guide refreshed.' : ' Guide refresh failed.';
      if (!report.catalog_updated || report.guide_updated === false) error = catalog + guide;
      else message = catalog + guide;
    });
  }

  onMount(() => { void loadEditor(); });

  function addChannels(channels: CatalogChannel[]) {
    if (!catalogReady) return;
    const added: UnpublishedChannel[] = [];
    const existing = new Set(selected);
    let number = nextNumber(unpublished);
    for (const channel of channels) {
      if (existing.has(channel.id)) continue;
      existing.add(channel.id);
      delete removedCache[channel.id];
      generatedEventNames.delete(channel.id);
      added.push({
        id: channel.id,
        number: String(number++),
        name: channel.name,
        name_override: null,
        provider_name: channel.name,
        group: channel.category,
        category: channel.suggested_category ?? null,
        event_slot: false,
        available: true,
        has_logo: channel.has_logo,
        guide_id: channel.guide_id,
        guide_name: channel.guide_name,
        guide_override: null,
        guide_status: channel.guide_name ? 'matched' : channel.guide_ambiguous ? 'ambiguous_name' : 'no_guide_id'
      });
    }
    if (!added.length) return;
    unpublished = [...unpublished, ...added];
    selectedId = added[0].id;
    error = '';
    message = added.length === 1 ? `${added[0].name} added to your lineup.` : `${added.length} channels added to your lineup.`;
  }

  function editChannels(ids: string[], changes: Partial<UnpublishedChannel>) {
    const edited = new Set(ids);
    for (const row of unpublished) {
      if (!edited.has(row.id)) continue;
      if (changes.name_override !== undefined) {
        generatedEventNames.delete(row.id);
      } else if (changes.event_slot && !row.name_override?.trim()) {
        row.name_override = eventSlotName(row);
        generatedEventNames.add(row.id);
      } else if (changes.event_slot === false && generatedEventNames.delete(row.id)) {
        row.name_override = null;
      }
      Object.assign(row, changes);
    }
    error = '';
  }

  function removeChannels(ids: string[]) {
    const removing = new Set(ids);
    for (const row of unpublished) {
      if (!removing.has(row.id)) continue;
      if (publishedRows?.has(row.id)) removedCache[row.id] = { ...row };
      else generatedEventNames.delete(row.id);
    }
    unpublished = unpublished.filter((channel) => !removing.has(channel.id));
    if (removing.has(selectedId)) selectedId = '';
    error = '';
    message = `${removing.size} ${removing.size === 1 ? 'channel' : 'channels'} removed from your draft.`;
  }

  function restoreChannels(channels: PublishedChannel[]) {
    const restoring = channels.filter((channel) => !selected.has(channel.id)).map((channel) => removedCache[channel.id] ?? {
      id: channel.id,
      number: channel.number,
      name: channel.name,
      name_override: channel.name,
      provider_name: channel.name,
      group: null,
      category: channel.category,
      event_slot: channel.event_slot,
      available: true,
      has_logo: channel.has_logo,
      guide_id: channel.guide_id,
      guide_name: null,
      guide_override: channel.guide_id,
      guide_status: channel.guide_id ? 'matched' as const : 'no_guide_id' as const
    });
    if (!restoring.length) return false;
    const numbers = new Set(unpublished.map((row) => channelNumberKey(row.number)));
    for (const row of restoring) {
      const key = channelNumberKey(row.number);
      if (numbers.has(key)) {
        error = `Channel number ${row.number} is already in use. Free that number before restoring these channels.`;
        message = '';
        return false;
      }
      numbers.add(key);
    }
    for (const row of restoring) delete removedCache[row.id];
    unpublished = [...unpublished, ...restoring];
    selectedId = restoring[0].id;
    error = '';
    message = restoring.length === 1 ? `${restoring[0].name} restored to your lineup.` : `${restoring.length} channels restored to your lineup.`;
    return true;
  }

  async function saveUnpublished() {
    const draft = selection(sortedChannels(unpublished));
    const saved = await api<UnpublishedChannel[]>('/unpublished', jsonRequest('PUT', draft));
    setUnpublished(saved, selectedId, draft);
  }

  function save() {
    return perform('Saving lineup…', async () => {
      await saveUnpublished();
      message = 'Lineup saved.';
    });
  }

  function reviewPublish() {
    return perform('Preparing publication…', async () => {
      const draft = selection(sortedChannels(unpublished));
      const channels = await api<UnpublishedChannel[]>('/publish-preview', jsonRequest('POST', draft));
      review = { channels, selection: draft, previous: published };
    });
  }

  function confirmPublish() {
    const approved = review;
    if (!approved || !reviewDiff.hasChanges) return;
    return perform('Publishing lineup…', async () => {
      review = null;
      const expected = publication(approved.channels);
      const result = await api<PublishReport>('/publish', jsonRequest('POST', {
        draft: savedDraft,
        selection: approved.selection,
        previous: approved.previous,
        expected
      }));
      setUnpublished(approved.channels, selectedId, approved.selection);
      for (const id of Object.keys(removedCache)) generatedEventNames.delete(id);
      removedCache = {};
      published = expected;
      scheduleRefreshTick += 1;
      message = `Published ${result.channels} channels with ${result.programs.toLocaleString()} program listings (${result.channels_with_programs} channels with guide data).`;
    });
  }
</script>

<svelte:head>
  <title>Lineup editor · Tally</title>
</svelte:head>

<main class="editor-frame page">
  {const showEditor = $derived(catalogReady || unpublished.length > 0 || published !== null)}
  <header class="toolbar">
    <div class="title-group">
      <h1>Lineup</h1>
      <span class={['live-status', { active: !!published }]}>
        {#if published}{published.channels.length} live on Plex{:else}Not published{/if}
      </span>
    </div>
    {#if refreshAvailable || showEditor}
      <div class="actions lineup-actions">
        {#if refreshAvailable}
          <button class="editor-button small" type="button" disabled={!!busy || dirty}
            title={dirty ? 'Save your lineup changes before refreshing' : 'Refresh stream and guide data'}
            onclick={refreshSources}>Refresh sources</button>
        {/if}
        {#if showEditor}
          {#if dirty}<span class="muted">Unsaved</span>{/if}
          {#if diff.hasChanges}
            <button class="diff-pill" type="button" disabled={!!busy || !canReview} onclick={reviewPublish}>
              {#if diff.added.length}<span class="add">+{diff.added.length}</span>{/if}
              {#if diff.changed.length}<span class="chg">~{diff.changed.length}</span>{/if}
              {#if diff.removed.length}<span class="rem">−{diff.removed.length}</span>{/if}
            </button>
          {/if}
          <button class="editor-button small" type="button" disabled={!!busy || !dirty} onclick={save}>Save</button>
          <button class="editor-button primary small" type="button"
            disabled={!!busy || !canReview} onclick={reviewPublish}>Publish</button>
        {/if}
      </div>
    {/if}
  </header>

  {#if busy || message}<p class="feedback muted" role="status">{busy || message}</p>{/if}
  {#if error}<p class="feedback error" role="alert">{error}</p>{/if}
  {#if hasUnavailable}
    <p class="feedback error" role="status">Remove unavailable channels before publishing.</p>
  {/if}

  {#if showEditor}
    <div class="workspace">
      <CatalogPanel {selected} refreshTick={catalogRevision} onadd={addChannels} disabled={!!busy} />
      <LineupPanel channels={unpublished} removed={diff.removed} {selectedId} published={publishedRows} {schedules} {schedulesLoading}
        disabled={!!busy} onselect={(id) => { selectedId = id; }} onedit={editChannels}
        onremove={removeChannels} onrestore={restoreChannels} />
    </div>
  {:else if !busy}
    <div class="editor-panel panel-message catalog-status">
      <p>The channel catalog is unavailable. Check the server configuration or wait for the startup import.</p>
      <button class="editor-button small" type="button" onclick={loadEditor}>Check again</button>
    </div>
  {/if}
</main>

<PublishDialog open={!!review} diff={reviewDiff} {schedules} {schedulesLoading} disabled={!!busy} canPublish={reviewDiff.hasChanges}
  onclose={() => { review = null; }} onconfirm={confirmPublish} />

<style>
  .page { display: grid; gap: var(--space-3); padding-block: var(--space-3) var(--space-6); }
  .toolbar { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2) var(--space-3); }
  .title-group { display: flex; align-items: center; gap: var(--space-2); }
  .toolbar h1 { font-size: 1.3rem; letter-spacing: -0.03em; }
  .live-status {
    padding: 0.15rem 0.55rem;
    border-radius: 999px;
    border: var(--border);
    font-size: 0.78rem;
    color: var(--color-muted);
  }
  .live-status.active {
    border-color: transparent;
    background: var(--color-live-bg);
    color: var(--color-live);
    font-weight: var(--weight-semibold);
  }
  .lineup-actions { margin-inline-start: auto; }
  @media (width < 36rem) {
    .lineup-actions { flex-basis: 100%; justify-content: end; }
  }
  .lineup-actions > .muted { font-size: var(--text-small); }
  .diff-pill {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    min-height: 2.25rem;
    padding: 0 var(--space-3);
    border-radius: var(--radius-control);
    border: var(--border);
    background: var(--color-surface);
    font: var(--text-small) var(--font-mono);
    font-weight: var(--weight-semibold);
    cursor: pointer;
  }
  .diff-pill:hover:not(:disabled) { background: var(--color-selected); }
  .diff-pill .add { color: var(--color-live); }
  .diff-pill .chg { color: var(--color-accent); }
  .diff-pill .rem { color: var(--color-danger); }
  .workspace {
    display: grid;
    gap: var(--space-4);
    grid-template-columns: minmax(0, 1fr);
    align-items: start;
  }
  .catalog-status { display: grid; gap: var(--space-3); justify-items: start; }
  .feedback { font-size: var(--text-small); }
  @media (width >= 65rem) {
    .page {
      display: flex;
      flex-direction: column;
      height: 100dvh;
      overflow: hidden;
      padding-block: var(--space-3);
    }
    .workspace {
      flex: 1;
      min-height: 0;
      grid-template-columns: minmax(0, 0.75fr) minmax(0, 1.25fr);
      align-items: stretch;
    }
  }
</style>

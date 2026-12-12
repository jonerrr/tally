<script lang="ts">
  import { beforeNavigate } from "$app/navigation";
  import { onMount } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import CatalogPanel from "#lib/CatalogPanel.svelte";
  import LineupPanel from "#lib/LineupPanel.svelte";
  import PlexSetup from "#lib/PlexSetup.svelte";
  import PublishDialog from "#lib/PublishDialog.svelte";
  import {
    api,
    computeDiff,
    displayName,
    entryNumber,
    groupValidationIssues,
    jsonRequest,
    moveEntries as moveEntriesHelper,
    newId,
    nextGroupStartNumber,
    nudgeEntries as nudgeEntriesHelper,
    draftSummary,
    updateGroup,
    type PublishPreview,
    renumberGroup,
    reorderGroups,
    resolveGroupOverlaps,
    selection,
    sortedGroups,
    type CatalogChannel,
    type EditorState,
    type GuideEntry,
    type InspectorTarget,
    type PublishedChannel,
    type PublishedLineup,
    type PublishReport,
    type RefreshReport,
    type Selection,
    type UnpublishedEntry,
    type UnpublishedGroup,
  } from "#lib/editor.ts";

  type RemovedCacheItem = {
    entry: UnpublishedEntry;
    groupId: string;
    index: number;
  };

  let tunerUrl = $state("");
  let refreshAvailable = $state(false);
  let catalogReady = $state(false);
  let catalogChannels = $state<CatalogChannel[]>([]);
  let groups = $state<UnpublishedGroup[]>([]);
  let published = $state<PublishedLineup | null>(null);
  let savedSelection = $state('{"groups":[]}');
  let savedDraft = $state<Selection>({ groups: [] });
  let target = $state<InspectorTarget>(null);
  let destinationGroupId = $state<string | null>(null);
  let lineupRef = $state<LineupPanel>();
  let busy = $state("Loading editor…");
  let message = $state("");
  let error = $state("");
  let review = $state<PublishPreview & {
    selection: Selection;
    previous: PublishedLineup | null;
  } | null>(null);

  const removedCache = new SvelteMap<string, RemovedCacheItem>();

  const catalogById = $derived(
    new Map(catalogChannels.map((channel) => [channel.id, channel])),
  );
  const groupIssues = $derived(groupValidationIssues(groups));
  const overlappingIds = $derived(groupIssues.overlappingIds);
  const hasInvalidGroups = $derived(
    groupIssues.overlappingIds.size > 0 || groupIssues.blankNameIds.size > 0,
  );
  const hasUnavailable = $derived(
    groups.some((group) => group.entries.some((entry) => !entry.available)),
  );
  const selectedIds = $derived(
    new Set(
      groups.flatMap((group) => group.entries.map((entry) => entry.id)),
    ),
  );
  const publishedRows = $derived(
    published ? new Map(published.channels.map((row) => [row.id, row])) : null,
  );
  const effectiveDestinationGroupId = $derived.by(() => {
    if (
      destinationGroupId &&
      groups.some((group) => group.id === destinationGroupId)
    ) {
      return destinationGroupId;
    }
    return resolveDestinationGroupId(groups, target);
  });
  const dirty = $derived(
    catalogReady && JSON.stringify(selection(groups)) !== savedSelection,
  );
  const diff = $derived(draftSummary(groups, published));
  const canSave = $derived(dirty && !hasInvalidGroups);
  const canReview = $derived(
    diff.hasChanges &&
      !hasUnavailable &&
      !hasInvalidGroups,
  );
  const reviewDiff = $derived(
    review ? computeDiff(review, review.previous) : null,
  );

  beforeNavigate((navigation) => {
    if (
      dirty &&
      (navigation.willUnload ||
        !window.confirm("Leave without saving your lineup changes?"))
    ) {
      navigation.cancel();
    }
  });

  async function perform(label: string, action: () => Promise<void>) {
    busy = label;
    error = "";
    message = "";
    try {
      await action();
    } catch (failure) {
      error =
        failure instanceof Error ? failure.message : "The request failed.";
    } finally {
      busy = "";
    }
  }

  function defaultTarget(nextGroups: UnpublishedGroup[]): InspectorTarget {
    for (const group of nextGroups) {
      if (group.entries.length > 0) {
        return { kind: "entry", id: group.entries[0].id };
      }
    }
    return nextGroups[0] ? { kind: "group", id: nextGroups[0].id } : null;
  }

  function hasTarget(
    nextGroups: UnpublishedGroup[],
    candidate: InspectorTarget,
  ): boolean {
    if (!candidate) return false;
    if (candidate.kind === "group") {
      return nextGroups.some((group) => group.id === candidate.id);
    }
    return nextGroups.some((group) =>
      group.entries.some((entry) => entry.id === candidate.id),
    );
  }

  function resolveDestinationGroupId(
    nextGroups: UnpublishedGroup[],
    candidate: InspectorTarget,
  ): string | null {
    if (
      candidate?.kind === "group" &&
      nextGroups.some((group) => group.id === candidate.id)
    ) {
      return candidate.id;
    }
    if (candidate?.kind === "entry") {
      const parent = nextGroups.find((group) =>
        group.entries.some((entry) => entry.id === candidate.id),
      );
      if (parent) return parent.id;
    }
    return nextGroups[nextGroups.length - 1]?.id ?? null;
  }

  function setUnpublished(
    nextGroups: UnpublishedGroup[],
    initialTarget = defaultTarget(nextGroups),
    draft = selection(nextGroups),
  ) {
    const ordered = sortedGroups(nextGroups);
    const inactive = new Map(groups.map((group) => [group.id, group.inactivePool]));
    groups = ordered.map((group) => group.pool ? group : { ...group, inactivePool: inactive.get(group.id) });
    savedSelection = JSON.stringify(selection(ordered));
    savedDraft = draft;
    target = initialTarget;
    if (
      !destinationGroupId ||
      !ordered.some((group) => group.id === destinationGroupId)
    ) {
      destinationGroupId = resolveDestinationGroupId(ordered, initialTarget);
    }
  }

  async function readEditor() {
    const state = await api<EditorState>("/editor");
    const [nextCatalog, nextPublished] = await Promise.all([
      state.catalog_ready
        ? api<CatalogChannel[]>("/catalog")
        : Promise.resolve<CatalogChannel[]>([]),
      state.has_publication
        ? api<PublishedLineup>("/lineup")
        : Promise.resolve<PublishedLineup | null>(null),
    ]);
    tunerUrl = state.tuner_url;
    refreshAvailable = state.refresh_available;
    catalogReady = state.catalog_ready;
    catalogChannels = nextCatalog;
    published = nextPublished;
    removedCache.clear();
    const preserved = hasTarget(state.unpublished, target)
      ? target
      : defaultTarget(state.unpublished);
    setUnpublished(state.unpublished, preserved, state.draft);
  }

  function loadEditor() {
    return perform("Loading editor…", readEditor);
  }

  function refreshSources() {
    return perform("Refreshing source data…", async () => {
      const report = await api<RefreshReport>("/refresh", { method: "POST" });
      await readEditor();
      const catalog = report.catalog_updated
        ? "Stream catalog refreshed."
        : "Stream catalog refresh failed.";
      const guide =
        report.guide_updated === null
          ? ""
          : report.guide_updated
            ? " Guide refreshed."
            : " Guide refresh failed.";
      if (!report.catalog_updated || report.guide_updated === false)
        error = catalog + guide;
      else message = catalog + guide;
    });
  }

  onMount(() => {
    void loadEditor();
  });

  function handleSelect(next: InspectorTarget) {
    target = next;
    const resolved = resolveDestinationGroupId(groups, next);
    if (resolved) destinationGroupId = resolved;
  }

  function addChannels(channels: CatalogChannel[]) {
    if (!catalogReady) return;
    let nextGroups = groups;
    let destGroupId = effectiveDestinationGroupId;
    if (!destGroupId) {
      destGroupId = newId();
      nextGroups = [
        {
          id: destGroupId,
          name: "General",
          start_number: 100,
          entries: [],
        },
      ];
    }
    const destGroup = nextGroups.find((group) => group.id === destGroupId)!;

    const existing = new SvelteSet(selectedIds);
    const added: UnpublishedEntry[] = [];
    for (const channel of channels) {
      if (existing.has(channel.id)) continue;
      existing.add(channel.id);

      const cached = removedCache.get(channel.id);
      if (cached) removedCache.delete(channel.id);

      const index = destGroup.entries.length + added.length;
      added.push({
        id: channel.id,
        number: entryNumber(destGroup, index),
        name: cached?.entry.name_override
          ? displayName(cached.entry)
          : channel.name,
        name_override: cached?.entry.name_override ?? null,
        provider_name: channel.name,
        category: cached?.entry.category ?? channel.suggested_category ?? null,
        available: true,
        has_logo: channel.has_logo,
        guide_id: cached?.entry.guide_id ?? channel.guide_id,
        guide_name: cached?.entry.guide_name ?? channel.guide_name,
        guide_override: cached?.entry.guide_override ?? null,
        guide_status:
          cached?.entry.guide_status ??
          (channel.guide_name
            ? "matched"
            : channel.guide_ambiguous
              ? "ambiguous_name"
              : "no_guide_id"),
      });
    }
    if (!added.length) return;

    groups = nextGroups.map((group) =>
      group.id === destGroupId
        ? renumberGroup({ ...group, entries: [...group.entries, ...added] })
        : group,
    );
    destinationGroupId = destGroupId;
    const firstAdded: InspectorTarget = { kind: "entry", id: added[0].id };
    target = firstAdded;
    void lineupRef?.scrollToTarget(firstAdded);
    error = "";
    message =
      added.length === 1
        ? `${added[0].name} added to ${destGroup.name || "lineup"}.`
        : `${added.length} channels added to ${destGroup.name || "lineup"}.`;
  }

  function createGroup() {
    const start_number = nextGroupStartNumber(groups);
    const existingNames = new Set(
      groups.map((group) => group.name.trim().toLowerCase()),
    );
    let index = groups.length + 1;
    let name = groups.length === 0 ? "General" : `Group ${index}`;
    while (existingNames.has(name.toLowerCase())) {
      index += 1;
      name = `Group ${index}`;
    }
    const created: UnpublishedGroup = {
      id: newId(),
      name,
      start_number,
      entries: [],
    };
    groups = sortedGroups([...groups, created]);
    target = { kind: "group", id: created.id };
    destinationGroupId = created.id;
    error = "";
    message = `Created group "${name}" starting at ${start_number}.`;
    return created.id;
  }

  function editGroup(
    groupId: string,
    changes: Partial<Pick<UnpublishedGroup, "name" | "start_number" | "pool">>,
  ) {
    groups = groups.map((group) =>
      group.id === groupId ? updateGroup(group, changes) : group,
    );
    error = "";
  }

  function sortAllGroups() {
    groups = sortedGroups(groups);
  }

  function resolveOverlaps() {
    groups = resolveGroupOverlaps(groups);
    error = "";
    message = "Adjusted overlapping group start numbers.";
  }

  function deleteGroup(groupId: string) {
    const removedGroup = groups.find((group) => group.id === groupId);
    if (!removedGroup) return;
    removedGroup.entries.forEach((entry, index) => {
      if (publishedRows?.has(entry.id)) {
        removedCache.set(entry.id, { entry: { ...entry }, groupId, index });
      }
    });
    groups = groups.filter((group) => group.id !== groupId);
    if (
      (target?.kind === "group" && target.id === groupId) ||
      (target?.kind === "entry" &&
        removedGroup.entries.some((entry) => entry.id === target!.id))
    ) {
      target = defaultTarget(groups);
    }
    if (destinationGroupId === groupId) {
      destinationGroupId = resolveDestinationGroupId(groups, target);
    }
    error = "";
    message = `Deleted group "${removedGroup.name || "Untitled"}".`;
  }

  function moveGroup(groupId: string, targetIndex: number) {
    groups = reorderGroups(groups, groupId, targetIndex);
    error = "";
  }

  function editEntries(ids: string[], changes: Partial<UnpublishedEntry>) {
    const edited = new Set(ids);
    groups = groups.map((group) => {
      let touched = false;
      const entries = group.entries.map((entry) => {
        if (!edited.has(entry.id)) return entry;
        touched = true;
        return { ...entry, ...changes };
      });
      return touched ? { ...group, entries } : group;
    });
    error = "";
  }

  function editEntryGuide(id: string, entry: GuideEntry | null) {
    if (entry !== null) {
      editEntries([id], {
        guide_override: entry.id,
        guide_id: entry.id,
        guide_name: entry.name,
        guide_status: "matched",
      });
      return;
    }
    const cat = catalogById.get(id);
    editEntries([id], {
      guide_override: null,
      guide_id: cat?.guide_id ?? null,
      guide_name: cat?.guide_name ?? null,
      guide_status: cat?.guide_name
        ? "matched"
        : cat?.guide_ambiguous
          ? "ambiguous_name"
          : "no_guide_id",
    });
  }

  function moveEntries(
    ids: string[],
    targetGroupId: string,
    targetIndex: number,
  ) {
    groups = moveEntriesHelper(groups, ids, targetGroupId, targetIndex);
    error = "";
  }

  function nudgeEntries(ids: string[], delta: -1 | 1) {
    groups = nudgeEntriesHelper(groups, ids, delta);
    error = "";
  }

  function removeChannels(ids: string[]) {
    const removing = new Set(ids);
    groups = groups.map((group) => {
      const kept: UnpublishedEntry[] = [];
      group.entries.forEach((entry, index) => {
        if (!removing.has(entry.id)) {
          kept.push(entry);
          return;
        }
        if (publishedRows?.has(entry.id)) {
          removedCache.set(entry.id, {
            entry: { ...entry },
            groupId: group.id,
            index,
          });
        }
      });
      return renumberGroup({ ...group, entries: kept });
    });
    if (target?.kind === "entry" && removing.has(target.id)) {
      target = null;
    }
    error = "";
    message = `${removing.size} ${removing.size === 1 ? "channel" : "channels"} removed from your draft.`;
  }

  function restoreChannels(channels: PublishedChannel[]) {
    let nextGroups = groups.map((group) => ({
      ...group,
      entries: [...group.entries],
    }));
    const existing = new SvelteSet(selectedIds);
    const restoredIds: string[] = [];

    for (const channel of channels) {
      if (existing.has(channel.id)) continue;
      existing.add(channel.id);

      const cached = removedCache.get(channel.id);
      if (cached) removedCache.delete(channel.id);

      const cat = catalogById.get(channel.id);
      const entry: UnpublishedEntry = cached?.entry ?? {
        id: channel.id,
        number: channel.number,
        name: channel.name,
        provider_name: cat?.name ?? channel.name,
        name_override: cat
          ? channel.name !== cat.name
            ? channel.name
            : null
          : channel.name,
        category: channel.category,
        available: Boolean(cat),
        has_logo: cat?.has_logo ?? channel.has_logo,
        guide_id: channel.guide_id,
        guide_name:
          cat && channel.guide_id === cat.guide_id ? cat.guide_name : null,
        guide_override: cat
          ? channel.guide_id !== cat.guide_id
            ? channel.guide_id
            : null
          : channel.guide_id,
        guide_status:
          cat && channel.guide_id === cat.guide_id
            ? cat.guide_name
              ? "matched"
              : cat.guide_ambiguous
                ? "ambiguous_name"
                : "no_guide_id"
            : channel.guide_id
              ? "matched"
              : "no_guide_id",
      };

      let dest =
        (cached
          ? nextGroups.find((group) => group.id === cached.groupId)
          : undefined) ??
        (effectiveDestinationGroupId
          ? nextGroups.find((group) => group.id === effectiveDestinationGroupId)
          : undefined) ??
        nextGroups[nextGroups.length - 1];

      if (!dest) {
        dest = {
          id: newId(),
          name: "General",
          start_number: 100,
          entries: [],
        };
        nextGroups.push(dest);
      }

      const insertAt =
        cached && cached.groupId === dest.id
          ? Math.max(0, Math.min(dest.entries.length, cached.index))
          : dest.entries.length;
      dest.entries.splice(insertAt, 0, entry);
      restoredIds.push(entry.id);
    }

    if (!restoredIds.length) return false;
    groups = sortedGroups(nextGroups);
    const firstRestored: InspectorTarget = { kind: "entry", id: restoredIds[0] };
    target = firstRestored;
    const resolvedDest = resolveDestinationGroupId(groups, firstRestored);
    if (resolvedDest) destinationGroupId = resolvedDest;
    void lineupRef?.scrollToTarget(firstRestored);
    error = "";
    message =
      restoredIds.length === 1
        ? "1 channel restored to your lineup."
        : `${restoredIds.length} channels restored to your lineup.`;
    return true;
  }

  async function saveUnpublished() {
    const ordered = sortedGroups(groups);
    const draft = selection(ordered);
    const saved = await api<UnpublishedGroup[]>(
      "/unpublished",
      jsonRequest("PUT", draft),
    );
    const preserved = hasTarget(saved, target) ? target : defaultTarget(saved);
    setUnpublished(saved, preserved, draft);
  }

  function save() {
    return perform("Saving lineup…", async () => {
      await saveUnpublished();
      message = "Lineup saved.";
    });
  }

  function reviewPublish() {
    return perform("Preparing publication…", async () => {
      const ordered = sortedGroups(groups);
      const draft = selection(ordered);
      const preview = await api<PublishPreview>(
        "/publish-preview",
        jsonRequest("POST", draft),
      );
      review = { ...preview, selection: draft, previous: published };
    });
  }

  function confirmPublish() {
    const approved = review;
    if (!approved || !reviewDiff?.hasChanges) return;
    return perform("Publishing lineup…", async () => {
      review = null;
      const expected = approved.lineup;
      const result = await api<PublishReport>(
        "/publish",
        jsonRequest("POST", {
          draft: savedDraft,
          selection: approved.selection,
          previous: approved.previous,
          expected,
          guide_revision: approved.guide_revision,
        }),
      );
      const preserved = hasTarget(approved.groups, target)
        ? target
        : defaultTarget(approved.groups);
      setUnpublished(approved.groups, preserved, approved.selection);
      removedCache.clear();
      published = expected;
      message = `Published ${result.channels} ${result.channels === 1 ? "channel" : "channels"} · ${result.programs.toLocaleString()} listings · ${result.channels_with_programs} with guide data.`;
    });
  }
</script>

<svelte:head>
  <title>Tally</title>
</svelte:head>

<main class="editor-frame page">
  {const showEditor = $derived(
    catalogReady || groups.length > 0 || published !== null,
  )}
  <header class="toolbar">
    <div class="title-group">
      <h1>Lineup</h1>
      <span class={["live-status", { active: !!published }]}>
        {#if published}{published.channels.length} live on Plex{:else}Not
          published{/if}
      </span>
    </div>
    {#if refreshAvailable || showEditor}
      <div class="actions lineup-actions">
        {#if refreshAvailable}
          <button
            class="editor-button small"
            type="button"
            disabled={!!busy || dirty}
            title={dirty
              ? "Save your lineup changes before refreshing"
              : "Refresh stream and guide data"}
            onclick={refreshSources}
          >
            Refresh sources
          </button>
        {/if}
        {#if showEditor}
          {#if dirty}<span class="muted">Unsaved</span>{/if}
          {#if diff.hasChanges}
            <button
              class="diff-pill"
              type="button"
              disabled={!!busy || !canReview}
              onclick={reviewPublish}
            >
              {#if diff.added}<span class="add">
                  +{diff.added}
                </span>{/if}
              {#if diff.changed}<span class="chg">
                  ~{diff.changed}
                </span>{/if}
              {#if diff.removed}<span class="rem">
                  −{diff.removed}
                </span>{/if}
            </button>
          {/if}
          <button
            class="editor-button small"
            type="button"
            disabled={!!busy || !canSave}
            onclick={save}
          >
            Save
          </button>
          <button
            class="editor-button primary small"
            type="button"
            disabled={!!busy || !canReview}
            onclick={reviewPublish}
          >
            Publish
          </button>
        {/if}
      </div>
    {/if}
  </header>

  {#if tunerUrl}<PlexSetup {tunerUrl} />{/if}

  {#if busy || message}<p class="feedback muted" role="status">
      {busy || message}
    </p>{/if}
  {#if error}<p class="feedback error" role="alert">{error}</p>{/if}
  {#if hasInvalidGroups}
    <div class="feedback-row error" role="status">
      <span>{groupIssues.summary ?? "Fix invalid group names or numbers before saving."}</span>
      {#if overlappingIds.size > 0}
        <button
          class="editor-button small"
          type="button"
          disabled={!!busy}
          onclick={resolveOverlaps}
        >Shift following groups</button>
      {/if}
    </div>
  {/if}
  {#if hasUnavailable}
    <p class="feedback error" role="status">
      Remove unavailable channels before publishing.
    </p>
  {/if}

  {#if showEditor}
    <div class="workspace">
      <CatalogPanel
        channels={catalogChannels}
        {catalogReady}
        {groups}
        destinationGroupId={effectiveDestinationGroupId}
        ondestinationchange={(next) => {
          destinationGroupId = next;
        }}
        selected={selectedIds}
        onadd={addChannels}
        disabled={!!busy}
      />
      <LineupPanel
        bind:this={lineupRef}
        {groups}
        removed={diff.restorable}
        {target}
        {overlappingIds}
        groupConflictMessages={groupIssues.messagesByGroup}
        published={publishedRows}
        disabled={!!busy}
        onselect={handleSelect}
        oncreategroup={createGroup}
        oneditgroup={editGroup}
        onsortgroups={sortAllGroups}
        onresolveoverlaps={resolveOverlaps}
        ondeletegroup={deleteGroup}
        onmovegroup={moveGroup}
        oneditentries={editEntries}
        oneditguide={editEntryGuide}
        onmoveentries={moveEntries}
        onnudgeentries={nudgeEntries}
        onremove={removeChannels}
        onrestore={restoreChannels}
      />
    </div>
  {:else if !busy}
    <div class="editor-panel panel-message catalog-status">
      <p>
        The channel catalog is unavailable. Check the server configuration or
        wait for the startup import.
      </p>
      <button class="editor-button small" type="button" onclick={loadEditor}>
        Check again
      </button>
    </div>
  {/if}
</main>

{#if review && reviewDiff}
  <PublishDialog
    diff={reviewDiff}
    groups={review.groups}
    schedules={review.schedules}
    disabled={!!busy}
    onclose={() => {
      review = null;
    }}
    onconfirm={confirmPublish}
  />
{/if}

<style>
  .page {
    display: grid;
    gap: var(--space-3);
    padding-block: var(--space-3) var(--space-6);
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
  }
  .title-group {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .toolbar h1 {
    font-size: 1.3rem;
    letter-spacing: -0.03em;
  }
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
  .lineup-actions {
    margin-inline-start: auto;
  }
  @media (width < 36rem) {
    .lineup-actions {
      flex-basis: 100%;
      justify-content: end;
    }
  }
  .lineup-actions > .muted {
    font-size: var(--text-small);
  }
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
  .diff-pill:hover:not(:disabled) {
    background: var(--color-selected);
  }
  .diff-pill .add {
    color: var(--color-live);
  }
  .diff-pill .chg {
    color: var(--color-accent);
  }
  .diff-pill .rem {
    color: var(--color-danger);
  }
  .workspace {
    display: grid;
    gap: var(--space-4);
    grid-template-columns: minmax(0, 1fr);
    align-items: start;
  }
  .catalog-status {
    display: grid;
    gap: var(--space-3);
    justify-items: start;
  }
  .feedback {
    font-size: var(--text-small);
  }
  .feedback-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    font-size: var(--text-small);
  }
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

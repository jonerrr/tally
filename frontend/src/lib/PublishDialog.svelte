<script lang="ts">
  import { displayName, eventScheduleLabel, type EventSchedules, type LineupDiff } from './editor';

  let { open, diff, schedules, schedulesLoading, disabled, canPublish, onclose, onconfirm }:
    {
      open: boolean;
      diff: LineupDiff;
      schedules: EventSchedules | null;
      schedulesLoading: boolean;
      disabled: boolean;
      canPublish: boolean;
      onclose: () => void;
      onconfirm: () => void;
    } = $props();

  function syncModal(node: HTMLDialogElement) {
    if (open && !node.open) node.showModal();
    else if (!open && node.open) node.close();
  }
</script>

<dialog {@attach syncModal} onclose={onclose} aria-labelledby="publish-dialog-title">
  <div class="dialog-body">
    <header class="dialog-header">
      <div>
        <h2 id="publish-dialog-title">Changes for Plex</h2>
        <p class="muted">
          +{diff.added.length} added · ~{diff.changed.length} changed · −{diff.removed.length} removed
        </p>
      </div>
    </header>

    <div class="diff-groups">
      {#if diff.added.length}
        <section>
          <h3>Adding ({diff.added.length})</h3>
          <ul>
            {#each diff.added as row (row.id)}
              <li>
                <span class="number">{row.number}</span>
                <span>
                  {displayName(row)}
                  {#if row.event_slot}<small class="muted">{eventScheduleLabel(row, schedules, schedulesLoading)}</small>{/if}
                </span>
                {#if row.category}<span class="muted">{row.category}</span>{/if}
              </li>
            {/each}
          </ul>
        </section>
      {/if}

      {#if diff.changed.length}
        <section>
          <h3>Changing ({diff.changed.length})</h3>
          <ul>
            {#each diff.changed as { channel, previous, fields } (channel.id)}
              <li>
                {const nextName = $derived(displayName(channel))}
                {const nextNumber = $derived(channel.number.trim())}
                <span class="number">
                  {previous.number !== nextNumber ? `${previous.number} → ` : ''}{nextNumber}
                </span>
                <span>
                  {previous.name !== nextName ? `${previous.name} → ` : ''}{nextName}
                  {#if channel.event_slot}<small class="muted">{eventScheduleLabel(channel, schedules, schedulesLoading)}</small>{/if}
                </span>
                <span class="muted">{fields.join(', ')}</span>
              </li>
            {/each}
          </ul>
        </section>
      {/if}

      {#if diff.removed.length}
        <section class="removed">
          <h3>Removing from Plex ({diff.removed.length})</h3>
          <ul>
            {#each diff.removed as row (row.id)}
              <li>
                <span class="number">{row.number}</span>
                <span>{row.name}</span>
                {#if row.category}<span class="muted">{row.category}</span>{/if}
              </li>
            {/each}
          </ul>
        </section>
      {/if}

      {#if !diff.hasChanges}
        <p class="muted">Your lineup matches what is currently live on Plex.</p>
      {/if}
    </div>

    <footer class="dialog-actions">
      <button class="editor-button small" type="button" {disabled} onclick={onclose}>Cancel</button>
      <button class="editor-button primary small" type="button"
        disabled={disabled || !canPublish} onclick={onconfirm}>Publish to Plex</button>
    </footer>
  </div>
</dialog>

<style>
  small { display: block; }
  dialog {
    margin: auto;
    padding: 0;
    width: min(36rem, calc(100vw - 2rem));
    max-height: min(80dvh, 42rem);
    border: var(--border);
    border-radius: var(--radius-panel);
    background: var(--color-surface);
    color: var(--color-text);
  }
  dialog::backdrop {
    background: rgba(10, 14, 22, 0.58);
  }
  .dialog-body {
    display: flex;
    flex-direction: column;
    max-height: min(80dvh, 42rem);
  }
  .dialog-header {
    padding: var(--space-4);
    border-block-end: var(--border);
  }
  .dialog-header h2 { font-size: 1.15rem; }
  .dialog-header p { font-size: var(--text-small); margin-block-start: 0.2rem; }
  .diff-groups {
    display: grid;
    gap: var(--space-3);
    padding: var(--space-4);
    overflow-y: auto;
  }
  section {
    border: var(--border);
    border-radius: var(--radius-control);
    overflow: hidden;
  }
  section h3 {
    padding: var(--space-2) var(--space-3);
    font-size: var(--text-small);
    background: var(--color-page);
  }
  section.removed h3 {
    color: var(--color-danger);
    background: var(--color-danger-bg);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--space-2) var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-block-start: var(--border);
    font-size: var(--text-small);
  }
  .number { font-family: var(--font-mono); color: var(--color-accent); }
  .dialog-actions {
    display: flex;
    justify-content: end;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border-block-start: var(--border);
  }
</style>

<script lang="ts">
  import { displayName, type LineupDiff } from './editor';

  let { open, diff, disabled, canPublish, onclose, onconfirm }:
    {
      open: boolean;
      diff: LineupDiff;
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
      <h2 id="publish-dialog-title">Changes for Plex</h2>
    </header>

    <div class="diff-groups">
      {#if diff.added.length}
        <section class="adding">
          <h3>Adding ({diff.added.length})</h3>
          <ul>
            {#each diff.added as row (row.id)}
              <li>
                <span class="number">{row.number}</span>
                <span class="name">{displayName(row)}</span>
                {#if row.category}<span class="meta">{row.category}</span>{/if}
              </li>
            {/each}
          </ul>
        </section>
      {/if}

      {#if diff.changed.length}
        <section class="changing">
          <h3>Changing ({diff.changed.length})</h3>
          <ul>
            {#each diff.changed as { channel, previous, fields } (channel.id)}
              <li>
                {const nextName = $derived(displayName(channel))}
                {const nextNumber = $derived(channel.number)}
                <span class="number">
                  {previous.number !== nextNumber ? `${previous.number} → ` : ''}{nextNumber}
                </span>
                <span class="name">{previous.name !== nextName ? `${previous.name} → ` : ''}{nextName}</span>
                <span class="meta">{fields.join(', ')}</span>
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
                <span class="name">{row.name}</span>
                {#if row.category}<span class="meta">{row.category}</span>{/if}
              </li>
            {/each}
          </ul>
        </section>
      {/if}

      {#if !diff.hasChanges}
        <p class="empty muted">Your lineup matches what is currently live on Plex.</p>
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
  dialog {
    margin: auto;
    padding: 0;
    width: min(44rem, calc(100vw - 2rem));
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
    max-height: min(82dvh, 44rem);
  }
  .dialog-header {
    padding: var(--space-3) var(--space-4);
    border-block-end: var(--border);
  }
  .dialog-header h2 {
    font-size: 1.1rem;
  }
  .diff-groups {
    overflow-y: auto;
    scrollbar-gutter: stable;
  }
  section + section {
    border-block-start: var(--border);
  }
  section h3 {
    position: sticky;
    top: 0;
    z-index: 1;
    padding: 0.4rem var(--space-4);
    border-block-end: var(--border);
    background: var(--color-page);
    font-size: 0.78rem;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--color-muted);
  }
  section.adding h3 { color: var(--color-live); }
  section.changing h3 { color: var(--color-accent); }
  section.removed h3 {
    color: var(--color-danger);
    background: color-mix(in oklab, var(--color-danger-bg) 60%, var(--color-surface));
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: baseline;
    gap: var(--space-3);
    padding: 0.45rem var(--space-4);
    font-size: var(--text-small);
    line-height: 1.35;
  }
  li + li {
    border-block-start: var(--border);
  }
  .number {
    min-width: 2.5rem;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    color: var(--color-accent);
  }
  section.removed .number,
  section.removed .name {
    color: var(--color-muted);
    text-decoration: line-through;
  }
  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .meta {
    white-space: nowrap;
    font-size: 0.78rem;
    color: var(--color-muted);
    text-align: end;
  }
  .empty {
    padding: var(--space-4);
    font-size: var(--text-small);
  }
  .dialog-actions {
    display: flex;
    justify-content: end;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border-block-start: var(--border);
  }
</style>

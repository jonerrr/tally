<script lang="ts">
  let { tunerUrl }: { tunerUrl: string } = $props();
  let copiedUrl = $state('');
  let copyFailed = $state(false);
  let resetTimer: ReturnType<typeof setTimeout>;

  function resetCopy() {
    clearTimeout(resetTimer);
    copiedUrl = '';
    copyFailed = false;
  }

  async function copy(url: string) {
    resetCopy();
    try {
      await navigator.clipboard.writeText(url);
      copiedUrl = url;
      resetTimer = setTimeout(resetCopy, 2000);
    } catch {
      copyFailed = true;
    }
  }
</script>

<details class="editor-panel" ontoggle={resetCopy}>
  <summary>Plex setup</summary>
  <div class="urls">
    {#each [['Tuner URL', tunerUrl], ['XMLTV guide URL', tunerUrl + '/guide.xml']] as [label, url] (label)}
      <div class="field">
        <label>
          {label}
          <input readonly value={url} onfocus={(event) => event.currentTarget.select()} />
        </label>
        <button type="button" class="editor-button" aria-live="polite"
          aria-label={`${copiedUrl === url ? 'Copied' : 'Copy'} ${label}`} onclick={() => copy(url)}>
          {copiedUrl === url ? 'Copied' : 'Copy'}
        </button>
      </div>
    {/each}
  </div>
  <p class="muted">If Plex runs on another machine, set <code>TUNER_URL</code> to an address it can reach.</p>
  {#if copyFailed}
    <p role="alert">Clipboard unavailable. Select the URL and copy it manually.</p>
  {/if}
</details>

<style>
  details { padding: var(--space-3); font-size: var(--text-small); }
  summary { cursor: pointer; font-weight: var(--weight-semibold); }
  .urls {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 26rem), 1fr));
    gap: var(--space-3);
    margin-block: var(--space-3);
  }
  .field { display: flex; align-items: end; gap: var(--space-2); }
  label { flex: 1; min-width: 0; }
  input { margin-top: 0.25rem; font-family: var(--font-mono); }
  button { min-width: 6rem; }
  p { margin-top: var(--space-2); }
</style>

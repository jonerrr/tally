<script lang="ts">
  import { onDestroy } from 'svelte';
  import { api, jsonRequest, type ChannelTestResult } from './editor';

  let { id, disabled = false }: { id: string; disabled?: boolean } = $props();
  let running = $state(false);
  let result = $state<ChannelTestResult | null>(null);
  let error = $state('');
  let pending: AbortController | undefined;

  async function test() {
    const request = new AbortController();
    pending = request;
    running = true;
    error = '';
    result = null;
    try {
      result = await api<ChannelTestResult>('/channel-test', {
        ...jsonRequest('POST', { id }), signal: request.signal
      });
    } catch (failure) {
      if (!request.signal.aborted) error = failure instanceof Error ? failure.message : 'Channel test failed.';
    } finally {
      if (!request.signal.aborted) running = false;
    }
  }

  onDestroy(() => pending?.abort());
</script>

<div class="diagnostic">
  <button class="editor-button small" type="button" disabled={disabled || running} onclick={test}>
    {running ? 'Testing stream…' : 'Test stream'}
  </button>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if result}
    <dl role="status">
      <div><dt>Input</dt><dd>{result.format}{result.provider_status ? ` · HTTP ${result.provider_status}` : ''}</dd></div>
      <div><dt>First transport data</dt><dd>{result.first_data_ms.toLocaleString()} ms</dd></div>
      <div><dt>Transport output ready</dt><dd>{result.playback_ready_ms.toLocaleString()} ms</dd></div>
      <div><dt>Detected codecs</dt><dd>{result.streams.map((stream) => stream.codec_name).filter(Boolean).join(', ') || 'Unknown in sampled data'}</dd></div>
      <div>
        <dt>Audio</dt>
        <dd>
          {#if result.audio_warning}
            Unverified. {result.audio_warning}.
          {:else if result.converted_audio_tracks}
            {result.converted_audio_tracks} converted to AC-3
          {:else if result.streams.some((stream) => stream.codec_type === 'audio')}
            Copied
          {:else}
            No audio detected
          {/if}
        </dd>
      </div>
    </dl>
  {/if}
</div>

<style>
  .diagnostic { display: grid; gap: var(--space-2); justify-items: start; font-size: var(--text-small); }
  dl { display: grid; gap: 0.2rem var(--space-3); margin: 0; width: 100%; }
  dl div { display: flex; gap: var(--space-2); justify-content: space-between; }
  dt { color: var(--color-muted); }
  dd { margin: 0; text-align: end; overflow-wrap: anywhere; }
</style>

<script lang="ts" generics="T">
  import type { Snippet } from 'svelte';

  let {
    items,
    itemHeight,
    getKey,
    overscan = 6,
    id,
    class: className = '',
    role,
    ariaLabel,
    viewportEl = $bindable<HTMLDivElement | undefined>(),
    row,
    overlay
  }: {
    items: readonly T[];
    itemHeight: number;
    getKey: (item: T) => string;
    overscan?: number;
    id?: string;
    class?: string;
    role?: string;
    ariaLabel?: string;
    viewportEl?: HTMLDivElement | undefined;
    row: Snippet<[item: T, index: number]>;
    overlay?: Snippet;
  } = $props();

  let viewportHeight = $state(0);
  let scrollTop = $state(0);

  const totalHeight = $derived(items.length * itemHeight);
  const maxScroll = $derived(Math.max(0, totalHeight - viewportHeight));
  const clampedScrollTop = $derived(Math.min(scrollTop, maxScroll));
  const startIndex = $derived(
    items.length === 0 ? 0 : Math.max(0, Math.floor(clampedScrollTop / itemHeight) - overscan)
  );
  const endIndex = $derived(
    items.length === 0
      ? 0
      : Math.min(items.length, Math.ceil((clampedScrollTop + viewportHeight) / itemHeight) + overscan)
  );
  const offsetY = $derived(startIndex * itemHeight);
  const visibleItems = $derived(items.slice(startIndex, endIndex));

  $effect(() => {
    if (viewportEl && viewportEl.scrollTop > maxScroll) {
      viewportEl.scrollTop = maxScroll;
    }
  });

  export function scrollToTop() {
    if (!viewportEl) return;
    viewportEl.scrollTop = 0;
    scrollTop = 0;
  }

  export function scrollToIndex(index: number, align: 'nearest' | 'start' = 'nearest') {
    if (!viewportEl || index < 0 || index >= items.length) return;
    const height = viewportEl.clientHeight || viewportHeight;
    const top = index * itemHeight;
    const bottom = top + itemHeight;
    if (align === 'start' || height === 0) {
      viewportEl.scrollTop = top;
      scrollTop = top;
      return;
    }
    if (top < viewportEl.scrollTop) {
      viewportEl.scrollTop = top;
      scrollTop = top;
    } else if (bottom > viewportEl.scrollTop + height) {
      const next = Math.max(0, bottom - height);
      viewportEl.scrollTop = next;
      scrollTop = next;
    }
  }
</script>

<div
  {id}
  bind:this={viewportEl}
  bind:clientHeight={viewportHeight}
  onscroll={(event) => {
    scrollTop = event.currentTarget.scrollTop;
  }}
  class={['virtual-viewport', className]}
  {role}
  aria-label={ariaLabel}
>
  <div class="virtual-spacer" style:height="{totalHeight}px">
    <div class="virtual-slice" style:transform="translateY({offsetY}px)">
      {#each visibleItems as item, idx (getKey(item))}
        <div class="virtual-row" style:height="{itemHeight}px">
          {@render row(item, startIndex + idx)}
        </div>
      {/each}
    </div>
    {@render overlay?.()}
  </div>
</div>

<style>
  .virtual-viewport {
    position: relative;
    overflow-y: auto;
    overflow-anchor: none;
  }
  .virtual-spacer {
    position: relative;
    width: 100%;
  }
  .virtual-slice {
    will-change: transform;
  }
  .virtual-row {
    box-sizing: border-box;
    contain: layout style;
  }
</style>

<script lang="ts">
  import { tick } from 'svelte';
  import VirtualList from './VirtualList.svelte';

  export type ComboboxCategory = { name: string; channels: number };

  type Option = {
    key: string;
    value: string | null;
    label: string;
    count: number;
  };

  let {
    categories,
    totalChannels,
    value,
    onchange,
    labelId
  }: {
    categories: ComboboxCategory[];
    totalChannels: number;
    value: string | null;
    onchange: (value: string | null) => void;
    labelId: string;
  } = $props();

  const listboxId = $props.id();
  let rootEl = $state<HTMLDivElement>();
  let inputEl = $state<HTMLInputElement>();
  let listRef = $state<VirtualList<Option>>();
  let open = $state(false);
  let filterQuery = $state('');
  let activeIndex = $state(0);
  let keyboardNav = false;
  let lastPointer = { x: -1, y: -1 };

  const selectedLabel = $derived(
    value === null ? '' : value === '' ? 'Uncategorized' : value
  );

  const allOptions = $derived.by<Option[]>(() => {
    const items: Option[] = [
      { key: '__all__', value: null, label: 'All categories', count: totalChannels }
    ];
    for (const item of categories) {
      items.push({
        key: item.name === '' ? '__uncategorized__' : `cat:${item.name}`,
        value: item.name,
        label: item.name || 'Uncategorized',
        count: item.channels
      });
    }
    return items;
  });

  const filteredOptions = $derived.by(() => {
    const normalized = filterQuery.trim().toLowerCase();
    if (!normalized) return allOptions;
    return allOptions.filter((option) => option.label.toLowerCase().includes(normalized));
  });

  const activeOptionId = $derived(
    open && filteredOptions[activeIndex]
      ? `${listboxId}-opt-${activeIndex}`
      : undefined
  );

  async function openMenu() {
    if (open) return;
    open = true;
    filterQuery = '';
    const selectedIdx = filteredOptions.findIndex((option) => option.value === value);
    activeIndex = selectedIdx >= 0 ? selectedIdx : 0;
    await tick();
    listRef?.scrollToIndex(activeIndex, 'nearest');
  }

  function closeMenu() {
    open = false;
    filterQuery = '';
  }

  function selectOption(option: Option) {
    onchange(option.value);
    closeMenu();
  }

  function clearSelection(event: MouseEvent) {
    event.preventDefault();
    onchange(null);
    filterQuery = '';
    if (open) {
      activeIndex = 0;
      listRef?.scrollToTop();
    }
    inputEl?.focus();
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      if (!open) {
        void openMenu();
        return;
      }
      if (filteredOptions.length > 0) {
        keyboardNav = true;
        activeIndex = (activeIndex + 1) % filteredOptions.length;
        listRef?.scrollToIndex(activeIndex);
      }
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      if (!open) {
        void openMenu();
        return;
      }
      if (filteredOptions.length > 0) {
        keyboardNav = true;
        activeIndex = (activeIndex - 1 + filteredOptions.length) % filteredOptions.length;
        listRef?.scrollToIndex(activeIndex);
      }
    } else if (event.key === 'Enter' && open) {
      const option = filteredOptions[activeIndex];
      if (option) {
        event.preventDefault();
        selectOption(option);
      }
    } else if (event.key === 'Escape' && open) {
      event.preventDefault();
      event.stopPropagation();
      closeMenu();
    }
  }

  function handleWindowPointerDown(event: PointerEvent) {
    if (!open) return;
    if (event.target instanceof Node && rootEl?.contains(event.target)) return;
    closeMenu();
  }

  function handleFocusOut(event: FocusEvent) {
    if (!open) return;
    if (event.relatedTarget instanceof Node && rootEl?.contains(event.relatedTarget)) return;
    closeMenu();
  }
</script>

<svelte:window onpointerdown={handleWindowPointerDown} />

<div class="combobox" bind:this={rootEl} onfocusout={handleFocusOut}>
  <div class="combobox-field">
    <input
      bind:this={inputEl}
      type="text"
      role="combobox"
      autocomplete="off"
      spellcheck={false}
      aria-labelledby={labelId}
      aria-expanded={open}
      aria-controls={listboxId}
      aria-autocomplete="list"
      aria-activedescendant={activeOptionId}
      placeholder={open ? (selectedLabel || 'Filter categories…') : 'All categories'}
      value={open ? filterQuery : selectedLabel}
      onfocus={() => void openMenu()}
      onclick={() => void openMenu()}
      oninput={(event) => {
        if (!open) open = true;
        filterQuery = event.currentTarget.value;
        activeIndex = 0;
        listRef?.scrollToTop();
      }}
      onkeydown={handleKeydown}
    />
    <div class="combobox-actions">
      {#if value !== null}
        <button
          class="icon-btn"
          type="button"
          tabindex={-1}
          aria-label="Clear category filter"
          onpointerdown={(event) => event.preventDefault()}
          onclick={clearSelection}
        >×</button>
      {/if}
      <button
        class="icon-btn"
        type="button"
        tabindex={-1}
        aria-label={open ? 'Close categories' : 'Open categories'}
        onpointerdown={(event) => event.preventDefault()}
        onclick={() => {
          if (open) closeMenu();
          else {
            inputEl?.focus();
            void openMenu();
          }
        }}
      >▾</button>
    </div>
  </div>

  {#if open}
    <div
      role="presentation"
      class="combobox-popover"
      onpointerdown={(event) => {
        if (event.target instanceof Element && event.target.closest('button')) {
          event.preventDefault();
        }
      }}
      onpointermove={(event) => {
        if (event.clientX !== lastPointer.x || event.clientY !== lastPointer.y) {
          lastPointer = { x: event.clientX, y: event.clientY };
          keyboardNav = false;
        }
      }}
    >
      {#if filteredOptions.length === 0}
        <p class="empty-options muted">No matching categories</p>
      {:else}
        <VirtualList
          id={listboxId}
          bind:this={listRef}
          items={filteredOptions}
          itemHeight={36}
          getKey={(option) => option.key}
          overscan={5}
          role="listbox"
          ariaLabel="Catalog categories"
          class="combobox-list"
        >
          {#snippet row(option, index)}
            {const isSelected = $derived(option.value === value)}
            {const isActive = $derived(index === activeIndex)}
            <button
              id={`${listboxId}-opt-${index}`}
              type="button"
              role="option"
              aria-selected={isSelected}
              class={['option-row', { selected: isSelected, active: isActive }]}
              onpointermove={() => { if (!keyboardNav) activeIndex = index; }}
              onclick={() => selectOption(option)}
            >
              <span class="option-label" title={option.label}>{option.label}</span>
              <span class="option-count">{option.count.toLocaleString()}</span>
            </button>
          {/snippet}
        </VirtualList>
      {/if}
    </div>
  {/if}
</div>

<style>
  .combobox {
    position: relative;
    min-width: 0;
  }
  .combobox-field {
    position: relative;
  }
  .combobox-field input {
    padding-inline-end: 3.75rem;
  }
  .combobox-actions {
    position: absolute;
    inset-block: 0;
    inset-inline-end: 0.25rem;
    display: flex;
    align-items: center;
    gap: 0.1rem;
  }
  .icon-btn {
    display: grid;
    place-items: center;
    width: 1.7rem;
    height: 1.7rem;
    padding: 0;
    border: 0;
    border-radius: 0.3rem;
    background: transparent;
    color: var(--color-muted);
    font-size: 0.95rem;
    line-height: 1;
    cursor: pointer;
  }
  .icon-btn:hover {
    background: var(--color-selected);
    color: var(--color-text);
  }
  .combobox-popover {
    position: absolute;
    inset-inline: 0;
    top: calc(100% + 4px);
    z-index: 25;
    border: var(--border);
    border-radius: var(--radius-control);
    background: var(--color-surface);
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.22);
    overflow: hidden;
  }
  .combobox :global(.combobox-list) {
    max-height: 15.75rem;
    scrollbar-gutter: stable;
  }
  .option-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    width: 100%;
    height: 100%;
    padding: 0 var(--space-3);
    border: 0;
    background: transparent;
    color: var(--color-text);
    font-size: var(--text-small);
    text-align: start;
    cursor: pointer;
  }
  .option-row.active {
    background: color-mix(in oklab, var(--color-selected) 60%, var(--color-surface));
  }
  .option-row.selected {
    background: var(--color-selected);
    font-weight: var(--weight-semibold);
  }
  .option-label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .option-count {
    flex: none;
    color: var(--color-muted);
    font-variant-numeric: tabular-nums;
  }
  .empty-options {
    padding: var(--space-2) var(--space-3);
    font-size: var(--text-small);
  }
</style>

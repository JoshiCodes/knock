<script lang="ts">
	import Icon from '$lib/ui/Icon.svelte';
	import { ws, type Tab } from '$lib/state/workspace.svelte';
	import { methodColor } from '$lib/request';
	import { ContextMenu, MenuItem, MenuSeparator } from '@joshicodes/cock';
	import { copyAsCurl } from '$lib/copycurl';
	import { ui } from '$lib/state/ui.svelte';

	let menuTab = $state<Tab | null>(null);

	let dragFrom = $state<number | null>(null);
	let dragOver = $state<number | null>(null);

	function label(t: Tab) {
		if (t.kind !== 'request' || !t.draft) return '';
		if (t.draft.type === 'ws') return 'WS';
		if (t.draft.type === 'graphql') return 'GQL';
		return (t.draft.method ?? 'GET').slice(0, 6);
	}

	const specialIcon: Record<string, string> = {
		folder: 'folder',
		collection: 'layers',
		environment: 'globe',
		settings: 'settings',
		history: 'history'
	};
</script>

<ContextMenu label="Tab actions" class="flex h-9 shrink-0 items-stretch border-b border-line bg-sidebar">
	{#snippet children()}
	<div class="k-scroll flex min-w-0 flex-1 items-stretch overflow-y-hidden [scrollbar-width:none]" role="tablist">
		{#each ws.tabs as t, i (t.key)}
			{@const active = t.key === ws.activeKey}
			{@const dirty = ws.isDirty(t)}
			<div
				role="tab"
				tabindex="0"
				aria-selected={active}
				draggable="true"
				class="group relative flex max-w-[220px] shrink-0 items-center gap-1.5 border-r border-line pl-3 pr-1.5 {active ? 'bg-panel text-strong' : 'text-fg-muted hover:bg-hover/40'} {dragOver === i ? 'shadow-[inset_2px_0_0_var(--knock-cyan)]' : ''}"
				onclick={() => ws.activate(t.key)}
				ondblclick={() => ws.pin(t.key)}
				oncontextmenu={() => (menuTab = t)}
				onauxclick={(e) => {
					if (e.button === 1) ws.closeTab(t.key);
				}}
				onkeydown={(e) => {
					if (e.key === 'Enter') ws.activate(t.key);
				}}
				ondragstart={() => (dragFrom = i)}
				ondragover={(e) => {
					e.preventDefault();
					dragOver = i;
				}}
				ondragleave={() => (dragOver = null)}
				ondrop={() => {
					if (dragFrom !== null && dragFrom !== i) ws.moveTab(dragFrom, i);
					dragFrom = null;
					dragOver = null;
				}}
			>
				{#if active}<span class="absolute inset-x-0 top-0 h-0.5 bg-cyan"></span>{/if}
				{#if t.kind === 'request'}
					<span class="mono text-[10px] font-bold {t.draft?.type === 'http' ? methodColor(t.draft?.method) : 'text-soft'}">{label(t)}</span>
				{:else}
					<Icon name={specialIcon[t.kind] ?? 'file'} size={12} class="text-fg-subtle" />
				{/if}
				<span class="truncate {t.preview ? 'italic' : ''}">{t.draft?.name ?? t.title}</span>
				{#if t.sending}
					<span class="mono text-[10px] text-fg-subtle">…</span>
				{/if}
				<button
					class="grid size-5 shrink-0 place-items-center rounded hover:bg-hover"
					title="Close (Ctrl+W)"
					onclick={(e) => {
						e.stopPropagation();
						ws.closeTab(t.key);
					}}
				>
					{#if dirty}
						<span class="size-2 rounded-full bg-fg-muted group-hover:hidden"></span>
						<Icon name="x" size={11} class="hidden group-hover:block" />
					{:else}
						<Icon name="x" size={11} class="{active ? '' : 'opacity-0'} group-hover:opacity-100" />
					{/if}
				</button>
			</div>
		{/each}
	</div>
	<button class="grid w-9 shrink-0 place-items-center text-fg-muted hover:bg-hover/40 hover:text-fg" title="New request (Ctrl+T)" onclick={() => ws.newScratch()}>
		<Icon name="plus" />
	</button>
	{/snippet}
	{#snippet menu()}
		{#if menuTab}
			{@const t = menuTab}
			<MenuItem onselect={() => ws.closeTab(t.key)} hint="Ctrl+W">Close</MenuItem>
			<MenuItem onselect={() => ws.closeOthers(t.key)}>Close others</MenuItem>
			<MenuItem onselect={() => ws.closeOthers(t.key, true)}>Close to the right</MenuItem>
			<MenuItem onselect={() => ws.closeOthers('')}>Close all</MenuItem>
			{#if t.kind === 'request'}
				<MenuSeparator />
				<MenuItem onselect={() => ws.duplicateTab(t.key)}>Duplicate</MenuItem>
				<MenuItem onselect={() => copyAsCurl(t)} hint="Ctrl+Shift+C">Copy as cURL</MenuItem>
				{#if t.id && t.col}
					<MenuItem onselect={() => (ui.revealRequest = `${t.col}:${t.id}`)}>Show in sidebar</MenuItem>
				{/if}
			{/if}
		{/if}
	{/snippet}
</ContextMenu>

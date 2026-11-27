<script lang="ts">
	import { invoke } from '@tauri-apps/api/core';
	import { ws, type Tab } from '$lib/state/workspace.svelte';

	interface Inherited {
		name: string;
		value: string;
		enabled: boolean;
		source: string;
		source_name: string;
	}

	let { tab }: { tab: Tab } = $props();
	let list = $state<Inherited[]>([]);

	// Reload when the request moves or the collection's files change.
	$effect(() => {
		const col = tab.col;
		const id = tab.id;
		ws.collection(col);
		if (!col) {
			list = [];
			return;
		}
		invoke<Inherited[]>('inherited_headers', { col, requestId: id, folder: null })
			.then((l) => (list = l.filter((h) => h.name.trim())))
			.catch(() => (list = []));
	});

	let own = $derived(new Set((tab.draft?.headers ?? []).filter((h) => h.enabled !== false && h.name.trim()).map((h) => h.name.trim().toLowerCase())));

	function openSource(h: Inherited) {
		if (!tab.col) return;
		if (h.source) ws.openSpecial('folder', tab.col, h.source, h.source_name);
		else ws.openSpecial('collection', tab.col, null, h.source_name);
	}
</script>

{#if list.length}
	<div class="mt-5">
		<div class="k-label mb-1.5">Inherited</div>
		<div class="flex flex-col text-[12.5px]">
			{#each list as h}
				{@const replaced = own.has(h.name.trim().toLowerCase())}
				<div class="flex items-center gap-1.5 py-[3px] {h.enabled ? '' : 'opacity-50'}">
					<span class="mx-1.5 size-3.5 shrink-0"></span>
					<span class="mono w-[38%] min-w-0 truncate px-[7px] py-[5px] {replaced ? 'text-fg-subtle line-through' : 'text-soft'}">{h.name}</span>
					<span class="mono min-w-0 flex-1 truncate px-[7px] py-[5px] {replaced ? 'text-fg-subtle line-through' : 'text-fg-muted'}">{h.value}</span>
					<button class="shrink-0 px-2 text-[11.5px] text-fg-subtle hover:text-accent hover:underline" title="Edit where it is defined" onclick={() => openSource(h)}>
						{h.source ? h.source_name : 'collection'}
					</button>
				</div>
				{#if replaced}
					<div class="-mt-1 mb-0.5 pl-[42px] text-[11px] text-fg-subtle">replaced by this request's own {h.name}</div>
				{/if}
			{/each}
		</div>
	</div>
{/if}

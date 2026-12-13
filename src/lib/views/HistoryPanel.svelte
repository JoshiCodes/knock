<script lang="ts">
	import Icon from '$lib/ui/Icon.svelte';
	import { api } from '$lib/api';
	import type { HistoryEntry } from '$lib/types';
	import { formatMs, methodColor, statusColor, normalizeRequest } from '$lib/request';
	import { ws } from '$lib/state/workspace.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { ContextMenu, MenuItem, RelativeTime } from '@joshicodes/cock';

	let query = $state('');
	let entries = $state<HistoryEntry[]>([]);
	let timer: ReturnType<typeof setTimeout>;

	async function load() {
		entries = await api.history(query.trim());
	}

	$effect(() => {
		query;
		clearTimeout(timer);
		timer = setTimeout(load, 150);
	});

	// Refresh when a request finishes anywhere.
	$effect(() => {
		ws.tabs.map((t) => t.result?.at).join();
		load();
	});

	async function openEntry(h: HistoryEntry) {
		const d = await api.historyGet(h.id);
		const req = normalizeRequest(d.request);
		const key = `history:${h.id}`;
		if (!ws.tabs.some((t) => t.key === key)) {
			ws.tabs.push({
				key,
				kind: 'request',
				col: h.collection || null,
				id: null,
				title: req.name || h.url,
				preview: true,
				draft: req,
				saved: '',
				result: d.response
					? {
							at: Date.now(),
							result: {
								output: {
									request: null,
									response: d.response,
									auth: { kind: '', origin: null, source: null, steps: [], sent: [], warnings: [], flow_id: null },
									asserts: [],
									extracted: [],
									error: null,
									missing: [],
									retried: false
								},
								body_id: d.body_id,
								history_id: h.id,
								body_file: null
							}
						}
					: undefined
			});
		}
		ws.activate(key);
	}

	let menuEntry = $state<HistoryEntry | null>(null);
	let menuOpen = $state(false);
	let canSave = $derived(ws.collections.length > 0);

	function saveAsRequest(h: HistoryEntry) {
		if (canSave) dialogs.saveHistory(h);
	}

	// Ctrl+S on a focused entry saves it as a request instead of the active tab.
	function entryKey(e: KeyboardEvent, h: HistoryEntry) {
		if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 's') {
			e.preventDefault();
			e.stopPropagation();
			saveAsRequest(h);
		}
	}

	async function clearAll() {
		if (await dialogs.confirm('Clear the whole history?', 'This cannot be undone.', 'Clear')) {
			await api.historyDelete(null);
			load();
		}
	}
</script>

<div class="shrink-0 px-2 py-2">
	<label class="flex h-7 items-center gap-2 rounded border border-line bg-panel px-2 focus-within:border-cyan-deep">
		<Icon name="search" size={12} class="text-fg-subtle" />
		<input bind:value={query} class="min-w-0 flex-1 bg-transparent outline-none placeholder:text-fg-subtle" placeholder="URL, name, method, status" spellcheck="false" />
	</label>
</div>
<ContextMenu label="History entry actions" class="k-scroll min-h-0 flex-1" bind:open={menuOpen}>
	{#snippet children()}
		{#each entries as h (h.id)}
			<button
				class="group flex w-full flex-col gap-0.5 border-b border-line/60 px-3 py-1.5 text-left hover:bg-hover/50 {menuOpen && menuEntry?.id === h.id ? 'bg-hover/60' : ''}"
				onclick={() => openEntry(h)}
				oncontextmenu={() => (menuEntry = h)}
				onkeydown={(e) => entryKey(e, h)}
			>
				<div class="flex w-full items-center gap-2">
					<span class="mono text-[10.5px] font-bold {methodColor(h.method)}">{h.method}</span>
					<span class="mono text-[11px] {statusColor(h.status)}">{h.status ?? 'ERR'}</span>
					<span class="text-[11px] text-fg-subtle">{formatMs(h.duration_ms)}</span>
					<span class="flex-1"></span>
					<span class="text-[11px] text-fg-subtle"><RelativeTime date={h.at} format="short" /></span>
				</div>
				<span class="mono w-full truncate text-[11.5px] text-soft" title={h.url}>{h.url}</span>
			</button>
		{:else}
			<p class="px-4 py-6 text-fg-muted">{query ? 'Nothing matches.' : 'Requests you send show up here.'}</p>
		{/each}
	{/snippet}
	{#snippet menu()}
		{#if menuEntry}
			{@const h = menuEntry}
			<MenuItem onselect={() => openEntry(h)}>Open</MenuItem>
			<span title={canSave ? undefined : 'Open a collection to save requests into'}>
				<MenuItem onselect={() => saveAsRequest(h)} disabled={!canSave} hint="Ctrl+S">Save as request…</MenuItem>
			</span>
		{/if}
	{/snippet}
</ContextMenu>
{#if entries.length}
	<div class="shrink-0 border-t border-line px-3 py-1.5">
		<button class="text-[12px] text-fg-subtle hover:text-delete" onclick={clearAll}>Clear history</button>
	</div>
{/if}

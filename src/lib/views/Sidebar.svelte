<script lang="ts">
	import { ContextMenu, DropdownMenu, MenuItem, MenuLabel, MenuSeparator, toast } from '@joshicodes/cock';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import { revealItemInDir } from '@tauri-apps/plugin-opener';
	import Icon from '$lib/ui/Icon.svelte';
	import { api, errorText } from '$lib/api';
	import { ws } from '$lib/state/workspace.svelte';
	import { ui } from '$lib/state/ui.svelte';
	import { fuzzy } from '$lib/fuzzy';
	import { methodColor, newRequest } from '$lib/request';
	import type { CollectionView, TreeNode } from '$lib/types';
	import HistoryPanel from './HistoryPanel.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { looksLikeCurl, parseCurl } from '$lib/curl';

	const ROW = 26;

	let panel = $state<'tree' | 'history'>('tree');
	let filter = $state('');
	let filterInput: HTMLInputElement | undefined = $state();
	let expanded = $state<Set<string>>(new Set(JSON.parse(localStorage.getItem('knock.expanded') ?? '[]')));
	let scrollTop = $state(0);
	let viewportH = $state(600);
	let selected = $state<string | null>(null);

	$effect(() => {
		if (ui.sidebarFilterRequest > 0) {
			panel = 'tree';
			queueMicrotask(() => filterInput?.focus());
		}
	});

	// "Show in sidebar" from a tab: open the folders above it and select it.
	$effect(() => {
		const target = ui.revealRequest;
		if (!target) return;
		const [col, ...rest] = target.split(':');
		const id = rest.join(':');
		const next = new Set(expanded);
		next.delete(`closed:${col}`);
		const segs = id.split('/');
		for (let i = 1; i < segs.length; i++) next.add(`${col}:${segs.slice(0, i).join('/')}`);
		expanded = next;
		persistExpanded();
		panel = 'tree';
		filter = '';
		selected = target;
		ui.revealRequest = null;
		queueMicrotask(() => {
			const i = rows.findIndex((r) => r.key === target);
			if (i >= 0) ensureVisible(i);
		});
	});

	function collapseAll() {
		expanded = new Set([...expanded].filter((k) => k.startsWith('closed:')));
		persistExpanded();
	}

	function persistExpanded() {
		localStorage.setItem('knock.expanded', JSON.stringify([...expanded]));
	}

	function toggle(key: string, force?: boolean) {
		const next = new Set(expanded);
		const open = force ?? !next.has(key);
		if (open) next.add(key);
		else next.delete(key);
		expanded = next;
		persistExpanded();
	}

	interface Row {
		key: string;
		col: CollectionView;
		node: TreeNode | null; // null = collection root
		depth: number;
		hits?: number[];
	}

	let rows = $derived.by(() => {
		const out: Row[] = [];
		const q = filter.trim();
		for (const col of ws.collections) {
			const rootKey = `${col.id}:`;
			if (q) {
				const matches: { row: Row; score: number }[] = [];
				const walk = (nodes: TreeNode[], depth: number, path: string) => {
					for (const n of nodes) {
						if (n.node === 'folder') walk(n.children, depth + 1, `${path}${n.name}/`);
						else {
							const m = fuzzy(q, `${path}${n.name}`);
							if (m) {
								const offset = path.length;
								matches.push({
									row: { key: `${col.id}:${n.id}`, col, node: n, depth: 1, hits: m.hits.filter((h) => h >= offset).map((h) => h - offset) },
									score: m.score
								});
							}
						}
					}
				};
				walk(col.tree.children, 1, '');
				if (matches.length) {
					out.push({ key: rootKey, col, node: null, depth: 0 });
					matches.sort((a, b) => b.score - a.score);
					out.push(...matches.map((m) => m.row));
				}
				continue;
			}
			out.push({ key: rootKey, col, node: null, depth: 0 });
			if (!expanded.has(rootKey) && expanded.has(`closed:${col.id}`)) continue;
			const walk = (nodes: TreeNode[], depth: number) => {
				for (const n of nodes) {
					const key = `${col.id}:${n.id}`;
					out.push({ key, col, node: n, depth });
					if (n.node === 'folder' && expanded.has(key)) walk(n.children, depth + 1);
				}
			};
			walk(col.tree.children, 1);
		}
		return out;
	});

	let first = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 10));
	let last = $derived(Math.min(rows.length, Math.ceil((scrollTop + viewportH) / ROW) + 10));

	function collapsedRoot(col: CollectionView) {
		return expanded.has(`closed:${col.id}`);
	}

	function toggleRoot(col: CollectionView) {
		toggle(`closed:${col.id}`);
	}

	function activeKeyFor(r: Row) {
		const t = ws.active;
		return t && t.col === r.col.id && t.id === r.node?.id;
	}

	function click(r: Row, e: MouseEvent) {
		selected = r.key;
		ws.focusCol = r.col.id;
		// One click on the collection opens its settings; the chevron folds it.
		if (!r.node) return ws.openSpecial('collection', r.col.id, null, r.col.name);
		if (r.node.node === 'folder') {
			if (e.detail === 2) ws.openSpecial('folder', r.col.id, r.node.id, r.node.name);
			else toggle(r.key);
			return;
		}
		ws.openRequest(r.col.id, r.node.id, e.detail < 2);
	}

	function keydown(e: KeyboardEvent) {
		const idx = rows.findIndex((r) => r.key === selected);
		const r = rows[idx];
		if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
			e.preventDefault();
			const next = rows[Math.max(0, Math.min(rows.length - 1, idx + (e.key === 'ArrowDown' ? 1 : -1)))];
			if (next) {
				selected = next.key;
				ensureVisible(rows.indexOf(next));
			}
		} else if (!r) {
			return;
		} else if (e.key === 'ArrowRight' && r.node?.node === 'folder') toggle(r.key, true);
		else if (e.key === 'ArrowLeft' && r.node?.node === 'folder') toggle(r.key, false);
		else if (e.key === 'Enter' && r.node) {
			if (r.node.node === 'folder') toggle(r.key);
			else ws.openRequest(r.col.id, r.node.id, false);
		} else if (e.key === 'F2' && r.node) ui.renaming = r.key;
		else if (e.key === 'Delete' && r.node) remove(r);
	}

	let scroller: HTMLDivElement | undefined = $state();
	function ensureVisible(i: number) {
		if (!scroller) return;
		const top = i * ROW;
		if (top < scroller.scrollTop) scroller.scrollTop = top;
		else if (top + ROW > scroller.scrollTop + viewportH) scroller.scrollTop = top + ROW - viewportH;
	}

	// ---------------------------------------------------------------- actions

	let menuRow = $state<Row | null>(null);

	function folderOf(r: Row | null): string {
		if (!r?.node) return '';
		if (r.node.node === 'folder') return r.node.id;
		const i = r.node.id.lastIndexOf('/');
		return i < 0 ? '' : r.node.id.slice(0, i);
	}

	async function addRequest(r: Row | null, kind: 'http' | 'graphql' | 'ws' = 'http') {
		const col = r?.col.id ?? ws.focusCol;
		if (!col) return ws.newScratch(kind);
		const folder = folderOf(r);
		try {
			const res = await api.requestCreate(col, folder, newRequest(kind));
			ws.upsert(res.collection);
			if (folder) toggle(`${col}:${folder}`, true);
			await ws.openRequest(col, res.id, false);
			ui.renaming = `${col}:${res.id}`;
		} catch (e) {
			toast.error('Could not create request', { description: errorText(e) });
		}
	}

	// Ctrl+C on a request puts a marker on the clipboard; copying anything else replaces it.
	let copied: { col: string; id: string; marker: string } | null = null;
	function copyNode(e: ClipboardEvent) {
		const r = rows.find((x) => x.key === selected);
		if (!r?.node || !e.clipboardData) return;
		e.preventDefault();
		if (r.node.node === 'folder') {
			toast.info('Folders cannot be copied yet', { description: 'Copy the requests inside, or duplicate them from the menu.' });
			return;
		}
		const marker = `knock:request ${r.col.id} ${r.node.id}`;
		copied = { col: r.col.id, id: r.node.id, marker };
		e.clipboardData.setData('text/plain', marker);
		toast.success(`Copied "${r.node.name}"`, { description: 'Ctrl+V pastes it into the selected folder.' });
	}

	async function paste(e: ClipboardEvent) {
		const text = e.clipboardData?.getData('text/plain') ?? '';
		if (copied && text === copied.marker) {
			e.preventDefault();
			const src = copied;
			const r = rows.find((x) => x.key === selected) ?? null;
			const col = r?.col.id ?? src.col;
			const folder = r ? folderOf(r) : '';
			const srcFolder = src.id.includes('/') ? src.id.slice(0, src.id.lastIndexOf('/')) : '';
			try {
				let res;
				if (col === src.col && folder === srcFolder) res = await api.duplicate(col, src.id);
				else res = await api.requestCreate(col, folder, await api.requestGet(src.col, src.id));
				ws.upsert(res.collection);
				if (folder) toggle(`${col}:${folder}`, true);
				await ws.openRequest(col, res.id, false);
				selected = `${col}:${res.id}`;
			} catch (err) {
				toast.error('Could not paste the request', { description: errorText(err) });
			}
			return;
		}
		await pasteCurl(e);
	}

	/** Ctrl+V with a cURL command creates a request in the selected folder. */
	async function pasteCurl(e: ClipboardEvent) {
		const text = e.clipboardData?.getData('text/plain') ?? '';
		if (!looksLikeCurl(text)) return;
		e.preventDefault();
		const r = rows.find((x) => x.key === selected) ?? null;
		const col = r?.col.id ?? ws.focusCol;
		if (!col) return;
		try {
			const req = await parseCurl(text);
			const res = await api.requestCreate(col, folderOf(r), req);
			ws.upsert(res.collection);
			await ws.openRequest(col, res.id, false);
			toast.success('Request created from cURL');
		} catch (err) {
			toast.error('Could not import cURL', { description: errorText(err) });
		}
	}

	async function addFolder(r: Row | null) {
		const col = r?.col.id ?? ws.focusCol;
		if (!col) return;
		const parent = folderOf(r);
		try {
			const res = await api.folderCreate(col, parent, 'New folder');
			ws.upsert(res.collection);
			if (parent) toggle(`${col}:${parent}`, true);
			ui.renaming = `${col}:${res.id}`;
		} catch (e) {
			toast.error('Could not create folder', { description: errorText(e) });
		}
	}

	async function duplicate(r: Row) {
		if (!r.node) return;
		try {
			const res = await api.duplicate(r.col.id, r.node.id);
			ws.upsert(res.collection);
			await ws.openRequest(r.col.id, res.id, false);
		} catch (e) {
			toast.error('Could not duplicate', { description: errorText(e) });
		}
	}

	async function remove(r: Row) {
		if (!r.node) return;
		const what = r.node.node === 'folder' ? `folder "${r.node.name}" and everything in it` : `"${r.node.name}"`;
		if (!(await dialogs.confirm(`Delete ${what}?`, 'The file is removed from disk. Use git to get it back.', 'Delete'))) return;
		try {
			ws.upsert(await api.remove(r.col.id, r.node.id));
			for (const t of [...ws.tabs]) {
				if (t.col === r.col.id && t.id && (t.id === r.node.id || t.id.startsWith(r.node.id + '/'))) ws.closeTab(t.key, true);
			}
		} catch (e) {
			toast.error('Could not delete', { description: errorText(e) });
		}
	}

	let renameValue = $state('');
	$effect(() => {
		const key = ui.renaming;
		if (!key) return;
		const r = rows.find((x) => x.key === key);
		renameValue = r?.node?.name ?? '';
	});

	async function commitRename(r: Row) {
		const name = renameValue.trim();
		ui.renaming = null;
		if (!r.node || !name || name === r.node.name) return;
		try {
			const res = await api.rename(r.col.id, r.node.id, name);
			ws.upsert(res.collection);
			ws.retarget(r.col.id, r.node.id, res.id);
			for (const t of ws.tabs) if (t.col === r.col.id && t.id === res.id && t.draft) {
				t.draft.name = name;
				t.title = name;
				if (t.saved) t.saved = JSON.stringify({ ...JSON.parse(t.saved), name });
			}
		} catch (e) {
			toast.error('Could not rename', { description: errorText(e) });
		}
	}

	function focusInput(node: HTMLInputElement) {
		node.focus();
		node.select();
	}

	// ---------------------------------------------------------------- drag and drop

	let drag = $state<Row | null>(null);
	let dropAt = $state<{ key: string; where: 'before' | 'after' | 'into' } | null>(null);

	function dragOver(e: DragEvent, r: Row) {
		if (!drag || !r.node || drag.col.id !== r.col.id || drag.key === r.key) return;
		if (drag.node?.node === 'folder' && r.node.id.startsWith(drag.node.id + '/')) return;
		e.preventDefault();
		const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
		const y = (e.clientY - rect.top) / rect.height;
		const where = r.node.node === 'folder' && y > 0.25 && y < 0.75 ? 'into' : y < 0.5 ? 'before' : 'after';
		dropAt = { key: r.key, where };
	}

	async function drop(r: Row) {
		const d = drag;
		const at = dropAt;
		drag = null;
		dropAt = null;
		if (!d?.node || !r.node || !at) return;
		let folder: string;
		let index: number | null;
		if (at.where === 'into') {
			folder = r.node.id;
			index = null;
			toggle(r.key, true);
		} else {
			folder = folderOf({ ...r, node: { ...r.node, node: 'request' } as TreeNode });
			const siblings = siblingsOf(r.col, folder);
			let i = siblings.findIndex((s) => s.id === r.node!.id);
			const from = siblings.findIndex((s) => s.id === d.node!.id);
			if (from >= 0 && from < i) i -= 1;
			index = at.where === 'before' ? i : i + 1;
		}
		try {
			const res = await api.move(r.col.id, d.node.id, folder, index);
			ws.upsert(res.collection);
			ws.retarget(r.col.id, d.node.id, res.id);
		} catch (e) {
			toast.error('Could not move', { description: errorText(e) });
		}
	}

	function siblingsOf(col: CollectionView, folder: string): TreeNode[] {
		if (!folder) return col.tree.children;
		const n = ws.findNode(col.id, folder);
		return n?.node === 'folder' ? n.children : [];
	}

	async function openCollection() {
		const dir = await openDialog({ directory: true, title: 'Open collection folder' });
		if (typeof dir === 'string') await ws.open(dir);
	}

	function highlight(name: string, hits?: number[]) {
		if (!hits?.length) return [{ t: name, h: false }];
		const set = new Set(hits);
		const parts: { t: string; h: boolean }[] = [];
		for (let i = 0; i < name.length; i++) {
			const h = set.has(i);
			const lastPart = parts.at(-1);
			if (lastPart && lastPart.h === h) lastPart.t += name[i];
			else parts.push({ t: name[i], h });
		}
		return parts;
	}

	const methodLabel = (n: TreeNode) =>
		n.node === 'request' ? (n.type === 'ws' ? 'WS' : n.type === 'graphql' ? 'GQL' : (n.method ?? 'GET').slice(0, 6)) : '';
</script>

<aside class="flex h-full flex-col bg-sidebar" style:width="{ws.sidebarWidth}px">
	<div class="flex h-9 shrink-0 items-center gap-1 border-b border-line px-2">
		<button class="px-1.5 py-1 k-label {panel === 'tree' ? '!text-fg' : 'hover:!text-fg-muted'}" onclick={() => (panel = 'tree')}>Collections</button>
		<button class="px-1.5 py-1 k-label {panel === 'history' ? '!text-fg' : 'hover:!text-fg-muted'}" onclick={() => (panel = 'history')}>History</button>
		<div class="flex-1"></div>
		{#if panel === 'tree'}
			<button class="grid size-7 place-items-center rounded text-fg-muted hover:bg-hover hover:text-fg" title="Collapse all folders" onclick={collapseAll}>
				<Icon name="chevron-up" />
			</button>
			<DropdownMenu label="New" placement="bottom-end">
				{#snippet trigger(attrs)}
					<button {...attrs} class="grid size-7 place-items-center rounded text-fg-muted hover:bg-hover hover:text-fg" title="New">
						<Icon name="plus" />
					</button>
				{/snippet}
				<MenuItem onselect={() => addRequest(null)} hint="Ctrl+N">HTTP request</MenuItem>
				<MenuItem onselect={() => addRequest(null, 'graphql')}>GraphQL request</MenuItem>
				<MenuItem onselect={() => addRequest(null, 'ws')}>WebSocket</MenuItem>
				<MenuItem onselect={() => addFolder(null)} disabled={!ws.focusCol}>Folder</MenuItem>
				<MenuSeparator />
				<MenuItem onselect={openCollection} hint="Ctrl+O">Open collection…</MenuItem>
				<MenuItem onselect={() => dialogs.newCollection()}>New collection…</MenuItem>
				<MenuItem onselect={() => dialogs.importer()}>Import…</MenuItem>
			</DropdownMenu>
		{/if}
	</div>

	{#if panel === 'history'}
		<HistoryPanel />
	{:else}
		<div class="shrink-0 px-2 py-2">
			<label class="flex h-7 items-center gap-2 rounded border border-line bg-panel px-2 focus-within:border-cyan-deep">
				<Icon name="filter" size={12} class="text-fg-subtle" />
				<input
					bind:this={filterInput}
					bind:value={filter}
					class="min-w-0 flex-1 bg-transparent outline-none placeholder:text-fg-subtle"
					placeholder="Filter requests"
					spellcheck="false"
					onkeydown={(e) => {
						if (e.key === 'Escape') {
							filter = '';
							filterInput?.blur();
						} else if (e.key === 'ArrowDown') {
							selected = rows.find((r) => r.node?.node === 'request')?.key ?? null;
							scroller?.focus();
						} else if (e.key === 'Enter') {
							const r = rows.find((x) => x.node?.node === 'request');
							if (r?.node) ws.openRequest(r.col.id, r.node.id, false);
						}
					}}
				/>
			</label>
		</div>

		{#if ws.collections.length === 0}
			<div class="px-4 py-6 text-fg-muted">
				<p class="mb-3">No collection open.</p>
				<div class="flex flex-col gap-1.5">
					<button class="text-left text-accent hover:underline" onclick={openCollection}>Open a folder</button>
					<button class="text-left text-accent hover:underline" onclick={() => dialogs.newCollection()}>Create a collection</button>
					<button class="text-left text-accent hover:underline" onclick={() => dialogs.importer()}>Import from OpenAPI, Postman, Bruno…</button>
				</div>
			</div>
		{:else}
			<ContextMenu label="Collection actions" class="min-h-0 flex-1">
				{#snippet children()}
					<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
					<div
						bind:this={scroller}
						bind:clientHeight={viewportH}
						class="k-scroll h-full outline-none"
						tabindex="0"
						role="tree"
						aria-label="Collections"
						onscroll={(e) => (scrollTop = (e.currentTarget as HTMLElement).scrollTop)}
						onkeydown={keydown}
						oncopy={copyNode}
						onpaste={paste}
					>
						<div style:height="{rows.length * ROW}px" class="relative">
							{#each rows.slice(first, last) as r, i (r.key)}
								{@const top = (first + i) * ROW}
								{@const isActive = activeKeyFor(r)}
								<!-- svelte-ignore a11y_click_events_have_key_events -->
								<div
									role="treeitem"
									aria-selected={selected === r.key}
									tabindex="-1"
									class="group absolute inset-x-0 flex items-center gap-1.5 pr-2 {isActive ? 'bg-hover text-strong' : selected === r.key ? 'bg-hover/60' : 'hover:bg-hover/50'} {dropAt?.key === r.key && dropAt.where === 'into' ? 'outline outline-1 -outline-offset-1 outline-cyan' : ''}"
									style:top="{top}px"
									style:height="{ROW}px"
									style:padding-left="{8 + r.depth * 14}px"
									draggable={!!r.node && ui.renaming !== r.key}
									ondragstart={(e) => {
										drag = r;
										e.dataTransfer?.setData('text/plain', r.key);
									}}
									ondragend={() => {
										drag = null;
										dropAt = null;
									}}
									ondragover={(e) => dragOver(e, r)}
									ondragleave={() => {
										if (dropAt?.key === r.key) dropAt = null;
									}}
									ondrop={(e) => {
										e.preventDefault();
										drop(r);
									}}
									onclick={(e) => click(r, e)}
									oncontextmenu={() => {
										menuRow = r;
										selected = r.key;
									}}
								>
									{#if dropAt?.key === r.key && dropAt.where !== 'into'}
										<span class="pointer-events-none absolute inset-x-2 h-0.5 bg-cyan {dropAt.where === 'before' ? 'top-0' : 'bottom-0'}"></span>
									{/if}
									{#if !r.node}
										<button
											class="-ml-1 grid size-5 place-items-center rounded text-fg-subtle hover:bg-hover hover:text-fg"
											aria-label={collapsedRoot(r.col) ? 'Expand collection' : 'Collapse collection'}
											onclick={(e) => {
												e.stopPropagation();
												toggleRoot(r.col);
											}}><Icon name={collapsedRoot(r.col) ? 'chevron-right' : 'chevron-down'} size={12} /></button
										>
										<span class="truncate font-bold text-strong">{r.col.name}</span>
										{#if r.col.problems.length}
											<span title="{r.col.problems.length} file(s) could not be read"><Icon name="alert" size={12} class="text-post" /></span>
										{/if}
									{:else if r.node.node === 'folder'}
										<Icon name={expanded.has(r.key) ? 'chevron-down' : 'chevron-right'} size={12} class="text-fg-subtle" />
										<Icon name="folder" size={13} class="text-fg-subtle" />
									{:else}
										<span class="mono w-9 shrink-0 text-right text-[10.5px] font-bold {r.node.type === 'http' ? methodColor(r.node.method) : 'text-soft'}">{methodLabel(r.node)}</span>
									{/if}
									{#if r.node}
										{#if ui.renaming === r.key}
											<input
												use:focusInput
												bind:value={renameValue}
												class="k-field !py-0.5 !font-sans"
												onclick={(e) => e.stopPropagation()}
												onkeydown={(e) => {
													e.stopPropagation();
													if (e.key === 'Enter') commitRename(r);
													if (e.key === 'Escape') ui.renaming = null;
												}}
												onblur={() => commitRename(r)}
											/>
										{:else}
											<span class="min-w-0 flex-1 truncate {r.node.node === 'folder' ? 'text-soft' : ''}">
												{#each highlight(r.node.name, r.hits) as p}<span class={p.h ? 'text-accent' : ''}>{p.t}</span>{/each}
											</span>
											{#if filter && r.node.id.includes('/')}
												<span class="truncate text-[11px] text-fg-subtle">{r.node.id.slice(0, r.node.id.lastIndexOf('/'))}</span>
											{/if}
										{/if}
									{:else}
										<span class="flex-1"></span>
									{/if}
								</div>
							{/each}
						</div>
					</div>
				{/snippet}
				{#snippet menu()}
					{#if menuRow}
						{@const r = menuRow}
						{#if !r.node || r.node.node === 'folder'}
							<MenuItem onselect={() => addRequest(r)}>New request</MenuItem>
							<MenuItem onselect={() => addRequest(r, 'graphql')}>New GraphQL request</MenuItem>
							<MenuItem onselect={() => addRequest(r, 'ws')}>New WebSocket</MenuItem>
							<MenuItem onselect={() => addFolder(r)}>New folder</MenuItem>
							<MenuSeparator />
						{/if}
						{#if r.node}
							{#if r.node.node === 'request'}
								<MenuItem onselect={() => ws.openRequest(r.col.id, r.node!.id, false)}>Open in new tab</MenuItem>
								<MenuItem onselect={() => duplicate(r)}>Duplicate</MenuItem>
							{:else}
								<MenuItem onselect={() => ws.openSpecial('folder', r.col.id, r.node!.id, r.node!.name)}>Folder settings</MenuItem>
								<MenuItem onselect={() => dialogs.runner(r.col.id, r.node!.id)}>Run folder</MenuItem>
							{/if}
							<MenuItem onselect={() => (ui.renaming = r.key)} hint="F2">Rename</MenuItem>
							<MenuItem onselect={() => revealItemInDir(`${r.col.root}/${r.node!.id}`)}>Show in file manager</MenuItem>
							<MenuSeparator />
							<MenuItem variant="danger" onselect={() => remove(r)} hint="Del">Delete</MenuItem>
						{:else}
							<MenuItem onselect={() => ws.openSpecial('collection', r.col.id, null, r.col.name)}>Collection settings</MenuItem>
							<MenuItem onselect={() => ws.openSpecial('environment', r.col.id, ws.env(r.col.id) ?? r.col.environments[0]?.id ?? null, 'Environments')}>Environments</MenuItem>
							<MenuItem onselect={() => dialogs.runner(r.col.id, '')}>Run collection</MenuItem>
							<MenuItem onselect={() => dialogs.openapiUpdate(r.col.id)}>Update from OpenAPI…</MenuItem>
							<MenuItem onselect={() => revealItemInDir(`${r.col.root}/knock.yaml`)}>Show in file manager</MenuItem>
							<MenuSeparator />
							<MenuItem onselect={() => ws.close(r.col.id)}>Close collection</MenuItem>
						{/if}
					{:else}
						<MenuLabel>Nothing selected</MenuLabel>
					{/if}
				{/snippet}
			</ContextMenu>
		{/if}
	{/if}
</aside>

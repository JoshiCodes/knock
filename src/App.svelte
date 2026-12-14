<script lang="ts">
	import { onMount } from 'svelte';
	import { listen } from '@tauri-apps/api/event';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import { Toaster, CommandPalette, type Command } from '@joshicodes/cock';
	import Titlebar from '$lib/views/Titlebar.svelte';
	import Sidebar from '$lib/views/Sidebar.svelte';
	import TabStrip from '$lib/views/TabStrip.svelte';
	import RequestView from '$lib/views/request/RequestView.svelte';
	import FolderView from '$lib/views/settings/FolderView.svelte';
	import CollectionSettings from '$lib/views/settings/CollectionSettings.svelte';
	import EnvironmentView from '$lib/views/settings/EnvironmentView.svelte';
	import AppSettings from '$lib/views/settings/AppSettings.svelte';
	import Welcome from '$lib/views/Welcome.svelte';
	import DialogHost from '$lib/views/dialogs/DialogHost.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { ui } from '$lib/state/ui.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { sendTab } from '$lib/send.svelte';
	import type { TreeNode } from '$lib/types';
	import { onDeepLink } from '$lib/deeplink';
	import { openDocs } from '$lib/help';
	import UpdateNotice from '$lib/views/UpdateNotice.svelte';
	import { updates } from '$lib/state/updates.svelte';
	import { copyAsCurl } from '$lib/copycurl';
	import { look } from '$lib/state/look.svelte';

	let ready = $state(false);

	onMount(() => {
		ws.restore().finally(() => (ready = true));
		updates.start();
		// Keep unsaved drafts safe across restarts and crashes.
		const draftTimer = setInterval(() => ready && ws.persistDrafts(), 4000);
		const saveDrafts = () => ws.persistDrafts();
		window.addEventListener('beforeunload', saveDrafts);
		const un = listen<{ collection: string; paths: string[] }>('collection-changed', (e) => {
			ws.onDiskChange(e.payload.collection, e.payload.paths);
		});
		const unLink = onDeepLink();
		return () => {
			clearInterval(draftTimer);
			window.removeEventListener('beforeunload', saveDrafts);
			un.then((f) => f());
			unLink.then((f) => f?.());
		};
	});

	// Ctrl+Enter from inside editors that do not know about tabs.
	let seenSend = 0;
	$effect(() => {
		if (ui.sendRequest !== seenSend) {
			seenSend = ui.sendRequest;
			const t = ws.active;
			if (t?.draft?.type !== 'ws') sendTab(t);
		}
	});

	async function openCollection() {
		const dir = await openDialog({ directory: true, title: 'Open collection folder' });
		if (typeof dir === 'string') await ws.open(dir);
	}

	function onKey(e: KeyboardEvent) {
		const mod = e.ctrlKey || e.metaKey;
		if (e.key === 'F1') {
			e.preventDefault();
			openDocs();
			return;
		}
		if (!mod) {
			if (e.key === 'F2' || e.key === 'Escape') return;
			return;
		}
		const k = e.key.toLowerCase();
		if (k === 'enter') {
			e.preventDefault();
			if (ws.active?.draft?.type === 'ws') ui.sendRequest += 1;
			else sendTab();
		} else if (k === 's' && !e.shiftKey) {
			e.preventDefault();
			ws.save();
		} else if (k === 't') {
			e.preventDefault();
			ws.newScratch();
		} else if (k === 'n' && !e.shiftKey) {
			e.preventDefault();
			ws.newScratch();
		} else if (k === 'w') {
			e.preventDefault();
			if (ws.activeKey) ws.closeTab(ws.activeKey);
		} else if (k === 'l') {
			e.preventDefault();
			ui.focusUrlRequest += 1;
		} else if (k === 'e') {
			e.preventDefault();
			ui.envMenuRequest += 1;
		} else if (k === 'o') {
			e.preventDefault();
			openCollection();
		} else if (k === 'p' || (k === 'f' && e.shiftKey)) {
			e.preventDefault();
			ui.sidebarFilterRequest += 1;
		} else if (k === 'd' && !e.shiftKey) {
			e.preventDefault();
			if (ws.activeKey) ws.duplicateTab(ws.activeKey);
		} else if (k === 'c' && e.shiftKey) {
			e.preventDefault();
			copyAsCurl();
		} else if (k === 'j' && e.shiftKey) {
			e.preventDefault();
			ui.toggleJsonModeRequest += 1;
		} else if (k === 'tab') {
			e.preventDefault();
			const i = ws.tabs.findIndex((t) => t.key === ws.activeKey);
			const next = ws.tabs[(i + (e.shiftKey ? -1 : 1) + ws.tabs.length) % ws.tabs.length];
			if (next) ws.activate(next.key);
		}
	}

	let commands = $derived.by((): Command[] => {
		const out: Command[] = [];
		for (const c of ws.collections) {
			const walk = (nodes: TreeNode[], path: string) => {
				for (const n of nodes) {
					if (n.node === 'folder') walk(n.children, `${path}${n.name} / `);
					else
						out.push({
							id: `req:${c.id}:${n.id}`,
							label: `${n.type === 'http' ? (n.method ?? 'GET') : n.type.toUpperCase()}  ${n.name}`,
							group: `Requests · ${c.name}`,
							keywords: [path, n.id],
							onselect: () => ws.openRequest(c.id, n.id, false)
						});
				}
			};
			walk(c.tree.children, '');
			for (const e of c.environments) {
				out.push({
					id: `env:${c.id}:${e.id}`,
					label: `Use environment ${e.name}`,
					group: `Environments · ${c.name}`,
					onselect: () => ws.setEnv(c.id, e.id)
				});
			}
		}
		out.push(
			{ id: 'a:new', label: 'New request', group: 'Actions', hint: 'Ctrl+T', onselect: () => ws.newScratch() },
			{ id: 'a:gql', label: 'New GraphQL request', group: 'Actions', onselect: () => ws.newScratch('graphql') },
			{ id: 'a:ws', label: 'New WebSocket', group: 'Actions', onselect: () => ws.newScratch('ws') },
			{ id: 'a:open', label: 'Open collection…', group: 'Actions', hint: 'Ctrl+O', onselect: openCollection },
			{ id: 'a:create', label: 'New collection…', group: 'Actions', keywords: ['openapi', 'swagger'], onselect: () => dialogs.newCollection() },
			{ id: 'a:import', label: 'Import from OpenAPI, Postman, Bruno, Insomnia or cURL…', group: 'Actions', onselect: () => dialogs.importer() },
			{ id: 'a:layout', label: 'Toggle response below / beside', group: 'Actions', onselect: () => ws.setLayout(ws.layout === 'columns' ? 'rows' : 'columns') },
			{ id: 'a:style-std', label: 'Style: standard', group: 'Actions', keywords: ['theme'], onselect: () => look.setStyle('standard') },
			{ id: 'a:style-green', label: 'Style: phosphor green', group: 'Actions', keywords: ['theme', 'crt', 'retro'], onselect: () => look.setStyle('green') },
			{ id: 'a:style-amber', label: 'Style: phosphor amber', group: 'Actions', keywords: ['theme', 'crt', 'retro'], onselect: () => look.setStyle('amber') },
			{ id: 'a:mask', label: ws.maskSecrets ? 'Show secrets' : 'Mask secrets', group: 'Actions', onselect: () => ws.setMask(!ws.maskSecrets) },
			{ id: 'a:settings', label: 'Settings', group: 'Actions', onselect: () => ws.openSpecial('settings', null, null, 'Settings') },
			{ id: 'a:docs', label: 'Documentation', group: 'Help', hint: 'F1', keywords: ['help', 'docs', 'manual'], onselect: () => openDocs() },
			{ id: 'a:docs-oauth', label: 'Documentation: OAuth 2.0 and OpenID Connect', group: 'Help', onselect: () => openDocs('oauth-2-0-and-openid-connect') },
			{ id: 'a:docs-format', label: 'Documentation: collection format', group: 'Help', onselect: () => openDocs('collection-format') },
			{ id: 'a:docs-keys', label: 'Documentation: keyboard shortcuts', group: 'Help', onselect: () => openDocs('keyboard-shortcuts') }
		);
		if (ws.focusCol) {
			const col = ws.focusCol;
			out.push(
				{ id: 'a:envs', label: 'Manage environments', group: 'Actions', onselect: () => ws.openSpecial('environment', col, ws.env(col) ?? ws.collection(col)?.environments[0]?.id ?? null, 'Environments') },
				{ id: 'a:run', label: 'Run collection', group: 'Actions', onselect: () => dialogs.runner(col, '') },
				{ id: 'a:openapi', label: 'Update collection from OpenAPI…', group: 'Actions', keywords: ['swagger', 'spec', 'sync'], onselect: () => dialogs.openapiUpdate(col) },
				{ id: 'a:colset', label: 'Collection settings', group: 'Actions', onselect: () => ws.openSpecial('collection', col, null, ws.collection(col)?.name ?? 'Collection') }
			);
		}
		return out;
	});

	// Sidebar resize
	let resizing = false;
	function startResize(e: PointerEvent) {
		resizing = true;
		(e.target as HTMLElement).setPointerCapture(e.pointerId);
	}
	function onResize(e: PointerEvent) {
		if (resizing) ws.setSidebarWidth(Math.max(200, Math.min(560, e.clientX)));
	}
</script>

<svelte:window onkeydown={onKey} />

<div class="flex h-full flex-col bg-panel text-fg">
	<Titlebar />
	<div class="flex min-h-0 flex-1">
		<Sidebar />
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			class="w-1 shrink-0 cursor-col-resize border-r border-line hover:bg-cyan/40"
			onpointerdown={startResize}
			onpointermove={onResize}
			onpointerup={() => (resizing = false)}
		></div>
		<main class="flex min-w-0 flex-1 flex-col">
			{#if ws.tabs.length}
				<TabStrip />
			{/if}
			<div class="min-h-0 flex-1">
				{#if ws.active}
					{@const t = ws.active}
					{#key t.key}
						{#if t.kind === 'request'}
							<RequestView tab={t} />
						{:else if t.kind === 'folder' && t.col && t.id}
							<FolderView col={t.col} id={t.id} />
						{:else if t.kind === 'collection' && t.col}
							<CollectionSettings col={t.col} />
						{:else if t.kind === 'environment' && t.col}
							<EnvironmentView col={t.col} bind:env={t.id} />
						{:else if t.kind === 'settings'}
							<AppSettings />
						{/if}
					{/key}
				{:else if ready}
					<Welcome />
				{/if}
			</div>
			<UpdateNotice />
		</main>
	</div>
</div>

<CommandPalette bind:open={ws.paletteOpen} {commands} placeholder="Find a request, environment or action" />
<DialogHost />
<Toaster position="bottom-right" />

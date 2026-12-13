<script lang="ts">
	import { Modal, Button, Field, Input, Select, toast } from '@joshicodes/cock';
	import { api, errorText } from '$lib/api';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { ui } from '$lib/state/ui.svelte';
	import type { HistoryEntry, TreeNode } from '$lib/types';

	let { entry }: { entry: HistoryEntry } = $props();

	const parentOf = (id: string) => (id.includes('/') ? id.slice(0, id.lastIndexOf('/')) : '');

	function pathOf(url: string) {
		try {
			return new URL(url).pathname;
		} catch {
			const rest = url.replace(/^[a-z][\w+.-]*:\/\//i, '');
			const i = rest.indexOf('/');
			return i < 0 ? '/' : rest.slice(i).split(/[?#]/)[0];
		}
	}

	// Where the entry came from, if that collection and folder are still there.
	function defaultFolder(col: string) {
		if (col !== entry.collection || !entry.request_id) return '';
		const folder = parentOf(entry.request_id);
		return !folder || ws.findNode(col, folder)?.node === 'folder' ? folder : '';
	}

	// The dialog is created per entry, so the defaults are taken once.
	function initial() {
		const col = ws.collection(entry.collection) ? entry.collection : (ws.focusCol ?? ws.collections[0]?.id ?? '');
		const name = entry.request_id && entry.name ? entry.name : `${entry.method} ${pathOf(entry.url)}`;
		return { col, folder: defaultFolder(col), name };
	}
	const start = initial();

	let col = $state(start.col);
	let folder = $state(start.folder);
	let name = $state(start.name);
	let open = $state(true);
	let busy = $state(false);

	let folders = $derived.by(() => {
		const c = ws.collection(col);
		const out = [{ value: '', label: 'Collection root' }];
		const walk = (nodes: TreeNode[], path: string) => {
			for (const n of nodes) {
				if (n.node !== 'folder') continue;
				out.push({ value: n.id, label: `${path}${n.name}` });
				walk(n.children, `${path}${n.name} / `);
			}
		};
		if (c) walk(c.tree.children, '');
		return out;
	});

	// The modal focuses its first button; start in the name instead.
	$effect(() => {
		const t = setTimeout(() => document.querySelector<HTMLInputElement>('[role="dialog"] [data-name]')?.select(), 30);
		return () => clearTimeout(t);
	});

	function pickCollection(v: string) {
		col = v;
		folder = defaultFolder(v);
	}

	function close() {
		open = false;
		dialogs.current = null;
	}

	async function save() {
		if (!col || !name.trim() || busy) return;
		busy = true;
		try {
			const res = await api.historySave(entry.id, col, folder, name.trim());
			ws.upsert(res.collection);
			close();
			await ws.openRequest(col, res.id, false);
			ui.revealRequest = `${col}:${res.id}`;
		} catch (e) {
			toast.error('Could not save the request', { description: errorText(e) });
		} finally {
			busy = false;
		}
	}

	// Enter saves, unless a button has focus (then the button decides).
	function onkeydown(e: KeyboardEvent) {
		if (e.key !== 'Enter' || e.isComposing || e.target instanceof HTMLButtonElement) return;
		e.preventDefault();
		e.stopPropagation();
		save();
	}
</script>

<Modal bind:open title="Save as request" description="Writes a new request file from this history entry. Secrets stay out of it." size="sm" onclose={close}>
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div class="flex flex-col gap-4" {onkeydown}>
		{#if ws.collections.length > 1}
			<Field label="Collection">
				{#snippet children(attrs)}
					<Select {...attrs} value={col} options={ws.collections.map((c) => ({ value: c.id, label: c.name }))} onchange={(e) => pickCollection((e.currentTarget as HTMLSelectElement).value)} />
				{/snippet}
			</Field>
		{/if}
		<Field label="Folder">
			{#snippet children(attrs)}
				<Select {...attrs} bind:value={folder} options={folders} />
			{/snippet}
		</Field>
		<Field label="Name">
			{#snippet children(attrs)}
				<Input {...attrs} bind:value={name} data-name />
			{/snippet}
		</Field>
	</div>
	{#snippet footer()}
		<div class="flex w-full justify-end gap-2">
			<Button variant="ghost" onclick={close}>Cancel</Button>
			<Button onclick={save} disabled={!col || !name.trim() || busy}>Save</Button>
		</div>
	{/snippet}
</Modal>

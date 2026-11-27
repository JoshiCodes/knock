<script lang="ts">
	import { invoke } from '@tauri-apps/api/core';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import { Modal, Button, Field, Input, Textarea, Alert, toast } from '@joshicodes/cock';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { errorText } from '$lib/api';
	import type { CollectionView } from '$lib/types';

	interface Report {
		collection_root: string;
		requests: number;
		folders: number;
		environments: string[];
		scripts_skipped: number;
		warnings: string[];
	}

	let open = $state(true);
	let source = $state('');
	let pasted = $state('');
	let dest = $state('');
	let detected = $state<string | null>(null);
	let busy = $state(false);
	let report = $state<Report | null>(null);

	const LABEL: Record<string, string> = {
		curl: 'cURL command',
		'postman-collection': 'Postman collection',
		'postman-environment': 'Postman environment',
		insomnia: 'Insomnia export',
		openapi: 'OpenAPI / Swagger'
	};

	$effect(() => {
		const t = pasted;
		if (!t.trim()) return void (detected = null);
		invoke<string | null>('import_detect', { text: t }).then((k) => (detected = k));
	});

	async function pickFile() {
		const p = await openDialog({ title: 'File to import', filters: [{ name: 'Collections and specs', extensions: ['json', 'yaml', 'yml'] }] });
		if (typeof p === 'string') {
			source = p;
			pasted = '';
		}
	}
	async function pickBruno() {
		const p = await openDialog({ directory: true, title: 'Bruno collection folder' });
		if (typeof p === 'string') {
			source = p;
			pasted = '';
		}
	}
	async function pickDest() {
		const p = await openDialog({ directory: true, title: 'Folder for the new knock collection' });
		if (typeof p === 'string') dest = p;
	}

	async function run() {
		if (!dest) return toast.info('Choose where the new collection goes');
		busy = true;
		try {
			const [r, view] = source
				? await invoke<[Report, CollectionView]>('import_source', { source, dest })
				: await invoke<[Report, CollectionView]>('import_text', { text: pasted, dest });
			ws.upsert(view);
			ws.focusCol = view.id;
			report = r;
		} catch (e) {
			toast.error('Import failed', { description: errorText(e) });
		} finally {
			busy = false;
		}
	}

	function close() {
		open = false;
		dialogs.current = null;
	}
</script>

<Modal bind:open title="Import" description="Creates a new knock collection from Postman, Bruno, Insomnia, OpenAPI or a cURL command. The source stays untouched." size="lg" onclose={close}>
	{#if report}
		<div class="flex flex-col gap-3">
			<p class="text-fg">
				Imported {report.requests} requests in {report.folders} folders{report.environments.length ? ` and ${report.environments.length} environments` : ''}.
			</p>
			<p class="mono text-[12px] text-fg-muted">{report.collection_root}</p>
			{#if report.scripts_skipped}
				<Alert variant="warning" title="{report.scripts_skipped} scripts were not run">
					knock never runs imported scripts. Their code is kept in the Docs tab of each request so you can turn them into assertions or extract rules.
				</Alert>
			{/if}
			{#if report.warnings.length}
				<div class="max-h-48 overflow-auto rounded border border-line p-2 text-[12px]">
					{#each report.warnings as w}<p class="py-0.5 text-post">{w}</p>{/each}
				</div>
			{/if}
		</div>
	{:else}
		<div class="flex flex-col gap-4">
			<div class="flex gap-2">
				<Button variant="outline" onclick={pickFile}>Choose file…</Button>
				<Button variant="outline" onclick={pickBruno}>Bruno folder…</Button>
				{#if source}<span class="mono flex min-w-0 items-center truncate text-[12px] text-fg-muted">{source}</span>{/if}
			</div>
			{#if !source}
				<Field label="Or paste" description={detected ? `Recognised: ${LABEL[detected] ?? detected}` : 'A cURL command, or the JSON/YAML of an export or spec'}>
					{#snippet children(attrs)}
						<Textarea {...attrs} bind:value={pasted} class="mono h-40 text-[12px]" placeholder="curl https://api.example.com/users -H 'Authorization: Bearer …'" />
					{/snippet}
				</Field>
			{/if}
			<Field label="New collection folder">
				{#snippet children(attrs)}
					<div class="flex gap-2">
						<Input {...attrs} bind:value={dest} class="mono flex-1" placeholder="/home/you/projects/api/knock" />
						<Button variant="outline" onclick={pickDest}>Choose…</Button>
					</div>
				{/snippet}
			</Field>
		</div>
	{/if}
	{#snippet footer()}
		<div class="flex w-full justify-end gap-2">
			{#if report}
				<Button onclick={close}>Done</Button>
			{:else}
				<Button variant="ghost" onclick={close}>Cancel</Button>
				<Button onclick={run} loading={busy} disabled={!dest || (!source && !pasted.trim())}>Import</Button>
			{/if}
		</div>
	{/snippet}
</Modal>

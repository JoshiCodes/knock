<script lang="ts">
	import { invoke } from '@tauri-apps/api/core';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import { Modal, Button, Field, Input, Textarea, Alert, toast } from '@joshicodes/cock';
	import SpecSource from '$lib/ui/SpecSource.svelte';
	import ChoiceList from '$lib/ui/ChoiceList.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { api, errorText } from '$lib/api';
	import type { ImportReport } from '$lib/types';

	type Kind = 'openapi' | 'postman' | 'bruno' | 'insomnia' | 'curl';

	const KINDS: { id: Kind; name: string; what: string }[] = [
		{ id: 'openapi', name: 'OpenAPI / Swagger', what: 'Requests per tag, parameters, bodies from schemas, servers as environments, auth' },
		{ id: 'postman', name: 'Postman', what: 'Collection v2 export with folders, variables and auth' },
		{ id: 'bruno', name: 'Bruno', what: 'A collection folder with its requests and environments' },
		{ id: 'insomnia', name: 'Insomnia', what: 'Export v4 with workspaces, folders and environments' },
		{ id: 'curl', name: 'cURL', what: 'One command becomes one request, credentials go to secrets' }
	];

	const LABEL: Record<string, string> = {
		curl: 'cURL command',
		'postman-collection': 'Postman collection',
		'postman-environment': 'Postman environment',
		insomnia: 'Insomnia export',
		openapi: 'OpenAPI / Swagger'
	};
	// What import_detect calls each source.
	const DETECTS: Record<Kind, string[]> = {
		openapi: ['openapi'],
		postman: ['postman-collection', 'postman-environment'],
		bruno: [],
		insomnia: ['insomnia'],
		curl: ['curl']
	};

	let open = $state(true);
	let kind = $state<Kind>('openapi');
	let source = $state('');
	let pasted = $state('');
	let baseUrl = $state('');
	let dest = $state('');
	let detected = $state<string | null>(null);
	let busy = $state(false);
	let report = $state<ImportReport | null>(null);

	let canPaste = $derived(kind !== 'bruno');
	let usesSource = $derived(kind !== 'curl');
	let ready = $derived(!!dest.trim() && (usesSource && source.trim() ? true : canPaste && !!pasted.trim()));
	let mismatch = $derived(detected && !DETECTS[kind].includes(detected) ? (LABEL[detected] ?? detected) : null);

	$effect(() => {
		const t = pasted;
		if (!t.trim()) return void (detected = null);
		invoke<string | null>('import_detect', { text: t }).then((k) => (detected = k));
	});

	function sourceChanged() {
		source = '';
		if (kind === 'bruno') pasted = '';
	}

	async function pickFile() {
		const filters = kind === 'postman' || kind === 'insomnia' ? [{ name: 'Export', extensions: ['json', 'yaml', 'yml'] }] : undefined;
		const p = await openDialog({ title: `${KINDS.find((k) => k.id === kind)?.name} file`, filters });
		if (typeof p === 'string') {
			source = p;
			pasted = '';
		}
	}
	async function pickBruno() {
		const p = await openDialog({ directory: true, title: 'Bruno collection folder' });
		if (typeof p === 'string') source = p;
	}
	async function pickDest() {
		const p = await openDialog({ directory: true, title: 'Folder for the new knock collection' });
		if (typeof p === 'string') dest = p;
	}

	async function run() {
		if (!dest) return toast.info('Choose where the new collection goes');
		if (!ready || busy) return;
		busy = true;
		const base = kind === 'openapi' ? baseUrl.trim() : null;
		try {
			const [r, view] =
				usesSource && source.trim()
					? await api.importSource(source.trim(), dest, null, base)
					: await api.importText(pasted, dest, null, base);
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

<Modal bind:open title="Import" description="Creates a new knock collection. The source stays untouched." size="lg" onclose={close}>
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
		<div class="flex flex-col gap-5">
			<ChoiceList bind:value={kind} options={KINDS} label="Import from" onchange={sourceChanged} />

			{#if kind === 'openapi'}
				<Field label="Spec" description="A file, or a URL knock fetches once. You can update the collection from it later.">
					{#snippet children(attrs)}<SpecSource {...attrs} bind:value={source} onpick={() => (pasted = '')} />{/snippet}
				</Field>
			{:else if kind === 'bruno'}
				<Field label="Bruno folder" description="The folder that holds bruno.json">
					{#snippet children(attrs)}
						<div class="flex gap-2">
							<Input {...attrs} bind:value={source} class="mono flex-1" placeholder="/home/you/projects/api/bruno" />
							<Button variant="outline" onclick={pickBruno}>Choose…</Button>
						</div>
					{/snippet}
				</Field>
			{:else if kind !== 'curl'}
				<Field label="File">
					{#snippet children(attrs)}
						<div class="flex gap-2">
							<Input {...attrs} bind:value={source} class="mono flex-1" placeholder={kind === 'postman' ? 'api.postman_collection.json' : 'Insomnia_export.json'} />
							<Button variant="outline" onclick={pickFile}>Choose file…</Button>
						</div>
					{/snippet}
				</Field>
			{/if}

			{#if canPaste && !(usesSource && source.trim())}
				<Field
					label={kind === 'curl' ? 'Command' : 'Or paste'}
					description={mismatch ? `This looks like a ${mismatch}. It is imported as that.` : detected ? `Recognised: ${LABEL[detected] ?? detected}` : undefined}
				>
					{#snippet children(attrs)}
						<Textarea
							{...attrs}
							bind:value={pasted}
							class="mono {kind === 'curl' ? 'h-32' : 'h-20'} text-[12px]"
							placeholder={kind === 'curl' ? "curl https://api.example.com/users -H 'Authorization: Bearer …'" : kind === 'openapi' ? 'openapi: 3.1.0' : 'The JSON of the export'}
						/>
					{/snippet}
				</Field>
			{/if}

			{#if kind === 'openapi'}
				<Field label="Base URL" description={'Every request uses {{baseUrl}}; this sets it in the local environment. Change it there any time.'}>
					{#snippet children(attrs)}<Input {...attrs} bind:value={baseUrl} class="mono" placeholder="from the spec's servers (or the URL's host)" spellcheck="false" />{/snippet}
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
				<Button onclick={run} loading={busy} disabled={!ready}>Import</Button>
			{/if}
		</div>
	{/snippet}
</Modal>

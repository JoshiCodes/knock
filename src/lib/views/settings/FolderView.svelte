<script lang="ts">
	import { plain } from '$lib/plain.svelte';
	import { toast } from '@joshicodes/cock';
	import KeyValueTable from '$lib/ui/KeyValueTable.svelte';
	import AuthPanel from '$lib/views/auth/AuthPanel.svelte';
	import { api, errorText } from '$lib/api';
	import { exportOpenapi } from '$lib/export';
	import { ws } from '$lib/state/workspace.svelte';
	import { HEADER_NAMES, headerValues } from '$lib/headers';
	import type { FolderMeta, KeyValue } from '$lib/types';
	import { dialogs } from '$lib/state/dialogs.svelte';

	let { col, id }: { col: string; id: string } = $props();

	let meta = $state<FolderMeta | null>(null);
	let saved = $state('');
	let varRows = $state<KeyValue[]>([]);

	async function load() {
		const m = await api.folderGet(col, id);
		m.headers ??= [];
		m.auth ??= 'inherit';
		meta = m;
		varRows = Object.entries(m.vars ?? {}).map(([name, value]) => ({ name, value }));
		saved = JSON.stringify(m);
	}
	$effect(() => {
		load();
	});

	let dirty = $derived(meta ? JSON.stringify(meta) !== saved : false);

	async function save() {
		if (!meta) return;
		meta.vars = Object.fromEntries(varRows.filter((r) => r.name).map((r) => [r.name, r.value]));
		try {
			ws.upsert(await api.folderSave(col, id, plain(meta)));
			saved = JSON.stringify(meta);
			toast.success('Folder saved');
		} catch (e) {
			toast.error('Could not save', { description: errorText(e) });
		}
	}

	function onKey(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key === 's') {
			e.preventDefault();
			e.stopPropagation();
			save();
		}
	}
</script>

<svelte:window onkeydowncapture={onKey} />

{#if meta}
	<div class="k-scroll h-full">
		<div class="mx-auto flex max-w-3xl flex-col gap-8 px-6 py-6">
			<div class="flex items-center gap-3">
				<div class="flex-1">
					<div class="k-label">Folder</div>
					<h1 class="text-[20px] font-bold text-strong">{meta.name ?? id}</h1>
					<div class="mono text-[12px] text-fg-subtle">{id}/folder.yaml</div>
				</div>
				<button class="rounded px-3 py-1.5 text-fg-muted hover:text-fg" onclick={() => dialogs.runner(col, id)}>Run folder</button>
				<button class="rounded px-3 py-1.5 text-fg-muted hover:text-fg" onclick={() => exportOpenapi(col, id, meta?.name ?? id)}>Export as OpenAPI</button>
				{#if dirty}<button class="rounded bg-accent px-4 py-1.5 font-bold text-accent-fg hover:bg-accent-hover" onclick={save} title="Save (Ctrl+S)">Save</button>{:else}<span class="px-4 py-1.5 text-fg-subtle">Saved</span>{/if}
			</div>
			<section>
				<h2 class="k-label mb-2">Headers</h2>
				<p class="mb-2 text-[12px] text-fg-subtle">Sent with every request in this folder and its sub folders, in addition to the collection's.</p>
				<KeyValueTable bind:rows={meta.headers!} nameSuggestions={HEADER_NAMES} valueSuggestions={headerValues} />
			</section>

			<section>
				<h2 class="k-label mb-2">Variables</h2>
				<KeyValueTable bind:rows={varRows} onchange={() => (meta!.vars = Object.fromEntries(varRows.filter((r) => r.name).map((r) => [r.name, r.value])))} />
			</section>

			<section>
				<h2 class="k-label mb-2">Cookies</h2>
				<p class="mb-3 text-[12px] text-fg-subtle">A folder can keep its own cookies, for example a frontend session apart from OIDC tests. Sub folders follow unless they choose something else.</p>
				<div class="flex flex-col gap-1.5">
					{#each [[undefined, 'Share the cookie jar of the parent folder or collection'], ['own', 'Own cookie jar for this folder'], ['off', 'No cookies']] as [mode, label]}
						<label class="flex items-center gap-2">
							<input type="radio" name="cookie-mode" class="size-3.5 accent-[var(--knock-cyan)]" checked={meta.cookies === mode} onchange={() => (meta!.cookies = mode as FolderMeta['cookies'])} />
							<span>{label}</span>
						</label>
					{/each}
				</div>
			</section>

			<section>
				<h2 class="k-label mb-2">Auth</h2>
				<p class="mb-2 text-[12px] text-fg-subtle">Requests in this folder that use "inherit" get this auth.</p>
				<div class="-mx-3"><AuthPanel bind:auth={meta.auth!} level="folder" {col} /></div>
			</section>
		</div>
	</div>
{/if}

<script lang="ts">
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import CodeEditor from '$lib/editor/CodeEditor.svelte';
	import KeyValueTable from '$lib/ui/KeyValueTable.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import JsonBody from '$lib/json/JsonBody.svelte';
	import VarInput from '$lib/ui/VarInput.svelte';
	import type { Tab } from '$lib/state/workspace.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import type { BodyType } from '$lib/types';
	import type { Lang } from '$lib/editor/cm';

	let { tab }: { tab: Tab } = $props();
	let body = $derived(tab.draft!.body!);

	const TYPES: { id: BodyType; label: string }[] = [
		{ id: 'none', label: 'None' },
		{ id: 'json', label: 'JSON' },
		{ id: 'raw', label: 'Raw' },
		{ id: 'form', label: 'Form URL-encoded' },
		{ id: 'multipart', label: 'Multipart' },
		{ id: 'binary', label: 'Binary' }
	];

	const RAW_TYPES = [
		{ ct: 'text/plain', label: 'Text', lang: 'text' },
		{ ct: 'application/xml', label: 'XML', lang: 'xml' },
		{ ct: 'text/html', label: 'HTML', lang: 'html' },
		{ ct: 'application/javascript', label: 'JavaScript', lang: 'javascript' },
		{ ct: 'text/csv', label: 'CSV', lang: 'text' }
	] as const;

	let rawLang = $derived<Lang>((RAW_TYPES.find((r) => r.ct === body.content_type)?.lang ?? 'text') as Lang);

	function root(): string {
		return ws.collection(tab.col)?.root ?? '';
	}
	function relative(p: string): string {
		const r = root();
		return r && p.startsWith(r + '/') ? p.slice(r.length + 1) : p;
	}
	async function pickFile(): Promise<string | null> {
		const p = await openDialog({ title: 'Choose file', defaultPath: root() || undefined });
		return typeof p === 'string' ? relative(p) : null;
	}
</script>

<div class="flex h-full flex-col">
	<div class="flex shrink-0 flex-wrap items-center gap-1 border-b border-line px-3 py-1.5">
		{#each TYPES as t}
			<button
				class="rounded px-2 py-1 text-[12px] {body.type === t.id ? 'bg-hover text-strong' : 'text-fg-muted hover:text-fg'}"
				onclick={() => (body.type = t.id)}>{t.label}</button
			>
		{/each}
		{#if body.type === 'raw'}
			<span class="flex-1"></span>
			<select class="k-field !w-auto !border-line !bg-input !font-sans" bind:value={() => body.content_type ?? 'text/plain', (v) => (body.content_type = v)}>
				{#each RAW_TYPES as r}<option value={r.ct}>{r.label}</option>{/each}
			</select>
		{/if}
	</div>

	<div class="min-h-0 flex-1">
		{#if body.type === 'none'}
			<p class="p-4 text-fg-subtle">This request has no body.</p>
		{:else if body.type === 'json'}
			<JsonBody bind:text={() => body.content ?? '', (v) => (body.content = v)} bind:jsonc={() => !!body.jsonc, (v) => (body.jsonc = v || undefined)} {tab} />
		{:else if body.type === 'raw'}
			<CodeEditor bind:value={() => body.content ?? '', (v) => (body.content = v)} lang={rawLang} />
		{:else if body.type === 'form'}
			<div class="p-3"><KeyValueTable bind:rows={body.form!} separator="=" /></div>
		{:else if body.type === 'multipart'}
			<div class="flex flex-col p-3 text-[12.5px]">
				{#each body.multipart! as part, i (i)}
					<div class="group flex items-center gap-1 border-b border-line/60 py-0.5 {part.enabled === false ? 'opacity-55' : ''}">
						<input
							type="checkbox"
							class="mx-1.5 size-3.5 accent-[var(--knock-cyan)]"
							checked={part.enabled !== false}
							onchange={(e) => (part.enabled = (e.currentTarget as HTMLInputElement).checked ? undefined : false)}
						/>
						<div class="flex w-[30%] min-w-0"><VarInput boxed bind:value={part.name} placeholder="Field" /></div>
						<div class="flex min-w-0 flex-1 items-center">
							{#if part.file !== undefined}
								<button class="mono flex min-w-0 flex-1 items-center gap-1.5 truncate px-[7px] py-[5px] text-left text-soft hover:text-fg" onclick={async () => (part.file = (await pickFile()) ?? part.file)}>
									<Icon name="file" size={12} />{part.file || 'Choose file…'}
								</button>
							{:else}
								<VarInput boxed bind:value={() => part.value ?? '', (v) => (part.value = v)} placeholder="Value" />
							{/if}
						</div>
						<button
							class="px-1.5 text-[11px] text-fg-subtle hover:text-fg"
							onclick={() => {
								if (part.file !== undefined) part.file = undefined;
								else {
									part.file = '';
									part.value = undefined;
								}
							}}>{part.file !== undefined ? 'text' : 'file'}</button
						>
						<button class="grid size-6 place-items-center text-fg-subtle opacity-0 hover:text-delete group-hover:opacity-100" onclick={() => body.multipart!.splice(i, 1)} title="Remove">
							<Icon name="x" size={12} />
						</button>
					</div>
				{/each}
				<div class="mt-2 flex gap-3">
					<button class="text-[12px] text-accent hover:underline" onclick={() => body.multipart!.push({ name: '', value: '' })}>Add field</button>
					<button
						class="text-[12px] text-accent hover:underline"
						onclick={async () => {
							const f = await pickFile();
							if (f) body.multipart!.push({ name: 'file', file: f });
						}}>Add file</button
					>
				</div>
			</div>
		{:else if body.type === 'binary'}
			<div class="p-4">
				<button class="flex items-center gap-2 rounded border border-line bg-input px-3 py-2 hover:border-border-strong" onclick={async () => (body.file = (await pickFile()) ?? body.file)}>
					<Icon name="upload" />
					<span class="mono">{body.file || 'Choose file…'}</span>
				</button>
				<p class="mt-2 text-[12px] text-fg-subtle">Paths inside the collection are stored relative to it, so the request works on other machines.</p>
			</div>
		{/if}
	</div>
</div>

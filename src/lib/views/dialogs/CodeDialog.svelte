<script lang="ts">
	import { invoke } from '@tauri-apps/api/core';
	import { Modal, Button, CopyButton, Switch } from '@joshicodes/cock';
	import CodeEditor from '$lib/editor/CodeEditor.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { plain } from '$lib/plain.svelte';
	import { errorText } from '$lib/api';
	import type { Request } from '$lib/types';

	let { tabKey }: { tabKey: string } = $props();
	let tab = $derived(ws.tabs.find((t) => t.key === tabKey));

	const LANGS = [
		['curl', 'cURL'],
		['fetch', 'JavaScript fetch'],
		['python-requests', 'Python requests'],
		['python-httpx', 'Python httpx'],
		['httpie', 'HTTPie'],
		['go', 'Go'],
		['powershell', 'PowerShell']
	] as const;

	let lang = $state<string>(localStorage.getItem('knock.codeLang') ?? 'curl');
	let resolve = $state(true);
	let code = $state('');
	let error = $state<string | null>(null);
	let open = $state(true);

	$effect(() => {
		localStorage.setItem('knock.codeLang', lang);
		if (!tab?.draft) return;
		const args = { col: tab.col, request_id: tab.id, request: plain(tab.draft) as Request, env: ws.env(tab.col) };
		invoke<string>('code_snippet', { args, lang, resolve })
			.then((c) => ((code = c), (error = null)))
			.catch((e) => (error = errorText(e)));
	});

	function close() {
		open = false;
		dialogs.current = null;
	}
	const editorLang = $derived(lang === 'fetch' ? 'javascript' : 'text');
</script>

<Modal bind:open title="Generate code" size="xl" onclose={close}>
	<div class="flex flex-col gap-3">
		<div class="flex flex-wrap items-center gap-1">
			{#each LANGS as [id, label]}
				<button class="rounded px-2.5 py-1 text-[12px] {lang === id ? 'bg-hover text-strong' : 'text-fg-muted hover:text-fg'}" onclick={() => (lang = id)}>{label}</button>
			{/each}
			<span class="flex-1"></span>
			<Switch size="sm" bind:checked={resolve}>Fill in variables</Switch>
		</div>
		{#if error}<p class="text-delete">{error}</p>{/if}
		<div class="h-[50vh] rounded border border-line">
			{#key `${lang}`}<CodeEditor value={code} lang={editorLang} readonly vars={false} />{/key}
		</div>
		<p class="text-[12px] text-fg-subtle">Secret values are masked; replace them before running the code. Auth that is computed per request (OAuth, signatures) is shown with the values of this moment.</p>
	</div>
	{#snippet footer()}
		<div class="flex w-full justify-end gap-2">
			<Button variant="ghost" onclick={close}>Close</Button>
			<CopyButton value={code} variant="solid" />
		</div>
	{/snippet}
</Modal>

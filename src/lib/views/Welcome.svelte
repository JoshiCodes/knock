<script lang="ts">
	import { onMount } from 'svelte';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import Icon from '$lib/ui/Icon.svelte';
	import { api } from '$lib/api';
	import { ws } from '$lib/state/workspace.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { Kbd } from '@joshicodes/cock';

	let recent = $state<string[]>([]);
	onMount(async () => {
		recent = (await api.recent()).filter((r) => !ws.collections.some((c) => c.root === r));
	});

	async function openCollection() {
		const dir = await openDialog({ directory: true, title: 'Open collection folder' });
		if (typeof dir === 'string') await ws.open(dir);
	}

	const home = (p: string) => p.replace(/^\/home\/[^/]+/, '~');
</script>

<div class="k-scroll h-full">
	<div class="mx-auto flex max-w-[620px] flex-col gap-10 px-8 py-16">
		<div>
			<img src="/wordmark.svg" alt="knock" class="h-9 [:root:not(.dark)_&]:hidden" />
			<img src="/wordmark-light.svg" alt="knock" class="hidden h-9 [:root:not(.dark)_&]:block" />
			<p class="mt-4 text-fg-muted">Knock on an API and see what comes back. Collections are folders of YAML files you keep in git.</p>
		</div>

		<div class="grid grid-cols-2 gap-px overflow-hidden rounded border border-line bg-line">
			{#each [
				{ label: 'New request', hint: 'Ctrl T', icon: 'plus', run: () => ws.newScratch() },
				{ label: 'Open collection', hint: 'Ctrl O', icon: 'folder', run: openCollection },
				{ label: 'New collection', hint: '', icon: 'layers', run: () => dialogs.newCollection() },
				{ label: 'Import', hint: 'Postman, Bruno, cURL', icon: 'download', run: () => dialogs.importer() }
			] as a}
				<button class="flex items-center gap-3 bg-panel px-4 py-4 text-left hover:bg-hover/50" onclick={a.run}>
					<Icon name={a.icon} class="text-accent" />
					<span class="flex-1 text-strong">{a.label}</span>
					{#if a.hint.startsWith('Ctrl')}<Kbd>{a.hint}</Kbd>{:else}<span class="text-[12px] text-fg-subtle">{a.hint}</span>{/if}
				</button>
			{/each}
		</div>

		{#if recent.length}
			<div>
				<div class="k-label mb-2">Recent</div>
				{#each recent as r}
					<div class="group flex items-center">
						<button class="mono min-w-0 flex-1 truncate py-1.5 text-left text-[12.5px] text-soft hover:text-accent" onclick={() => ws.open(r)}>{home(r)}</button>
						<button
							class="px-2 text-fg-subtle opacity-0 hover:text-fg group-hover:opacity-100"
							title="Remove from list"
							onclick={async () => {
								await api.recentForget(r);
								recent = recent.filter((x) => x !== r);
							}}><Icon name="x" size={12} /></button
						>
					</div>
				{/each}
			</div>
		{/if}

		<div class="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-[12.5px]">
			{#each [['Ctrl Enter', 'Send'], ['Ctrl S', 'Save'], ['Ctrl K', 'Find anything'], ['Ctrl P', 'Filter requests'], ['Ctrl E', 'Switch environment'], ['Ctrl L', 'Focus URL'], ['Ctrl Shift J', 'JSON form / code']] as [k, v]}
				<Kbd class="justify-self-start">{k}</Kbd><span class="text-fg-muted">{v}</span>
			{/each}
		</div>
	</div>
</div>

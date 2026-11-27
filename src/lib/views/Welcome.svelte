<script lang="ts">
	import { onMount } from 'svelte';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import Icon from '$lib/ui/Icon.svelte';
	import Mark from '$lib/ui/Mark.svelte';
	import { api } from '$lib/api';
	import { ws } from '$lib/state/workspace.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { openDocs } from '$lib/help';

	let recent = $state<string[]>([]);
	onMount(async () => {
		recent = (await api.recent()).filter((r) => !ws.collections.some((c) => c.root === r));
	});

	async function openCollection() {
		const dir = await openDialog({ directory: true, title: 'Open collection folder' });
		if (typeof dir === 'string') await ws.open(dir);
	}

	const home = (p: string) => p.replace(/^\/home\/[^/]+/, '~');
	// Last two segments, because collection folders are often just called "knock".
	const parts = (p: string) => {
		const segs = home(p).split('/');
		const name = segs.slice(-2).join('/');
		return { dir: segs.slice(0, -2).join('/') + '/', name };
	};

	const actions = [
		{ label: 'New request', keys: 'Ctrl T', run: () => ws.newScratch() },
		{ label: 'Open a collection folder', keys: 'Ctrl O', run: openCollection },
		{ label: 'Create a collection', keys: '', run: () => dialogs.newCollection() },
		{ label: 'Import from Postman, Bruno, Insomnia, OpenAPI or cURL', keys: '', run: () => dialogs.importer() }
	];
</script>

<div class="k-scroll h-full">
	<div class="mx-auto flex min-h-full max-w-[720px] flex-col justify-center gap-10 px-10 py-16">
		<div class="flex items-center gap-7">
			<!-- The peephole: the mark, large and quiet, like the view through a door. -->
			<div class="grid size-28 shrink-0 place-items-center rounded-full border border-line">
				<Mark size={72} class="text-hover [:root:not(.dark)_&]:text-line" />
			</div>
			<div>
				<h1 class="text-[26px] font-bold leading-tight tracking-tight text-strong">Nobody has knocked yet.</h1>
				<p class="mt-2 max-w-[48ch] text-fg-muted">Pick an API and see what comes back. Collections are folders of YAML files; they live in your repository, not in a cloud.</p>
			</div>
		</div>

		<div class="flex flex-col gap-10 pl-[140px]">
			<ul class="-ml-3 flex flex-col">
				{#each actions as a}
					<li>
						<button
							class="group flex w-full items-baseline gap-4 border-l-2 border-transparent py-1.5 pl-3 pr-2 text-left hover:border-cyan hover:bg-hover/40"
							onclick={a.run}
						>
							<span class="text-[14px] text-fg group-hover:text-strong">{a.label}</span>
							<span class="flex-1 border-b border-dotted border-line"></span>
							<span class="mono text-[11.5px] text-fg-subtle">{a.keys}</span>
						</button>
					</li>
				{/each}
			</ul>

			{#if recent.length}
				<div>
					<div class="k-label mb-2">Recent</div>
					<ul class="-ml-3 flex flex-col">
						{#each recent as r}
							{@const p = parts(r)}
							<li class="group flex items-center">
								<button class="flex min-w-0 flex-1 items-baseline gap-2 border-l-2 border-transparent py-1 pl-3 text-left hover:border-cyan hover:bg-hover/40" onclick={() => ws.open(r)}>
									<span class="shrink-0 text-strong">{p.name}</span>
									<span class="mono truncate text-[11.5px] text-fg-subtle">{p.dir}</span>
								</button>
								<button
									class="px-2 text-fg-subtle opacity-0 hover:text-fg group-hover:opacity-100"
									title="Remove from list"
									onclick={async () => {
										await api.recentForget(r);
										recent = recent.filter((x) => x !== r);
									}}><Icon name="x" size={12} /></button
								>
							</li>
						{/each}
					</ul>
				</div>
			{/if}

			<p class="mono flex flex-wrap gap-x-4 gap-y-1 text-[11.5px] text-fg-subtle">
				{#each [['Ctrl Enter', 'send'], ['Ctrl S', 'save'], ['Ctrl K', 'find'], ['Ctrl E', 'environment'], ['Ctrl Shift J', 'JSON form/code']] as [k, v]}
					<span class="whitespace-nowrap"><span class="text-fg-muted">{k}</span> {v}</span>
				{/each}
				<button class="whitespace-nowrap text-fg-muted underline decoration-dotted underline-offset-4 hover:text-fg" onclick={() => openDocs()}>F1 documentation</button>
			</p>
		</div>
	</div>
</div>

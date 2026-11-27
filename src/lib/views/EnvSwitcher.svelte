<script lang="ts">
	import { DropdownMenu, MenuItem, MenuLabel, MenuSeparator } from '@joshicodes/cock';
	import Icon from '$lib/ui/Icon.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { ui } from '$lib/state/ui.svelte';

	let { col }: { col: string } = $props();
	let collection = $derived(ws.collection(col));
	let current = $derived(collection?.environments.find((e) => e.id === ws.env(col)));
	let open = $state(false);

	$effect(() => {
		if (ui.envMenuRequest > 0) open = true;
	});
</script>

{#if collection}
	<DropdownMenu bind:open label="Environment" placement="bottom-start">
		{#snippet trigger(attrs)}
			<button
				{...attrs}
				class="flex h-7 max-w-[260px] items-center gap-2 rounded border border-line bg-panel pr-2 text-left hover:border-border-strong"
				title="Environment (Ctrl+E)"
			>
				<span class="h-full w-1 shrink-0 rounded-l" style:background={current?.color ?? 'transparent'}></span>
				<span class="truncate text-fg-muted">{collection.name}</span>
				<span class="text-fg-subtle">/</span>
				<span class="truncate {current ? 'text-strong' : 'text-fg-subtle'}">{current?.name ?? 'No environment'}</span>
				{#if current?.protected}
					<Icon name="lock" size={12} class="text-post" />
				{/if}
				<Icon name="chevron-down" size={12} class="text-fg-subtle" />
			</button>
		{/snippet}
		<MenuLabel>{collection.name}</MenuLabel>
		<MenuItem onselect={() => ws.setEnv(col, null)}>
			{#snippet icon()}<Icon name={!current ? 'check' : 'minus'} class={!current ? '' : 'opacity-0'} />{/snippet}
			No environment
		</MenuItem>
		{#each collection.environments as env (env.id)}
			<MenuItem onselect={() => ws.setEnv(col, env.id)} hint={env.protected ? 'protected' : undefined}>
				{#snippet icon()}<Icon name="check" class={current?.id === env.id ? '' : 'opacity-0'} />{/snippet}
				<span class="flex items-center gap-2">
					{#if env.color}<span class="inline-block size-2.5 rounded-sm" style:background={env.color}></span>{/if}
					{env.name}
				</span>
			</MenuItem>
		{/each}
		<MenuSeparator />
		<MenuItem onselect={() => ws.openSpecial('environment', col, current?.id ?? collection.environments[0]?.id ?? null, 'Environments')}>
			{#snippet icon()}<Icon name="layers" />{/snippet}
			Manage environments
		</MenuItem>
		{#if ws.collections.length > 1}
			<MenuSeparator />
			<MenuLabel>Switch collection</MenuLabel>
			{#each ws.collections.filter((c) => c.id !== col) as c (c.id)}
				<MenuItem onselect={() => (ws.focusCol = c.id)}>{c.name}</MenuItem>
			{/each}
		{/if}
	</DropdownMenu>
{/if}

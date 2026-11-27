<script lang="ts">
	import { api } from '$lib/api';
	import Icon from '$lib/ui/Icon.svelte';
	import { ws, type Tab } from '$lib/state/workspace.svelte';
	import type { CookieInfo } from '$lib/types';

	let { tab, cookies = false }: { tab: Tab; cookies?: boolean } = $props();
	let out = $derived(tab.result!.result.output);
	let resp = $derived(out.response);
	let jar = $state<CookieInfo[]>([]);

	// The jar the request used: the collection's, a folder's own, or none.
	let jarId = $derived(out.jar ?? null);
	let jarLabel = $derived(!jarId ? null : jarId.includes('/') ? `folder ${jarId.slice(jarId.indexOf('/') + 1)}` : 'collection');

	async function loadJar() {
		jar = jarId ? await api.cookies(jarId) : [];
	}
	$effect(() => {
		if (cookies) {
			tab.result;
			loadJar();
		}
	});

	async function del(c?: CookieInfo) {
		if (!jarId) return;
		await api.cookieDelete(jarId, c);
		loadJar();
	}
</script>

<div class="k-scroll selectable h-full p-3 text-[12.5px]">
	{#if !cookies}
		<div class="k-label mb-1.5">Response headers</div>
		{#each resp?.headers ?? [] as [k, v]}
			<div class="mono flex gap-3 border-b border-line/50 py-1">
				<span class="w-[34%] shrink-0 break-all text-get">{k}</span>
				<span class="min-w-0 break-all text-fg">{v}</span>
			</div>
		{/each}
		{#if out.request}
			<div class="k-label mb-1.5 mt-6">Request that was sent</div>
			<div class="mono mb-2 break-all text-fg"><span class="font-bold">{out.request.method}</span> {out.request.url}</div>
			{#each out.request.headers as [k, v]}
				<div class="mono flex gap-3 border-b border-line/50 py-1">
					<span class="w-[34%] shrink-0 break-all text-soft">{k}</span>
					<span class="min-w-0 break-all text-fg-muted">{ws.maskSecrets && /authorization|cookie|key|token/i.test(k) ? '••••••' : v}</span>
				</div>
			{/each}
		{/if}
	{:else}
		<div class="k-label mb-1.5">Set by this response</div>
		{#if !resp?.cookies.length}<p class="py-1 text-fg-subtle">None.</p>{/if}
		{#each resp?.cookies ?? [] as c}
			<div class="mono flex gap-3 border-b border-line/50 py-1">
				<span class="w-[24%] shrink-0 break-all text-get">{c.name}</span>
				<span class="min-w-0 flex-1 break-all text-fg">{c.value}</span>
				<span class="shrink-0 text-[11px] text-fg-subtle">{c.domain}{c.path} {c.http_only ? 'HttpOnly' : ''} {c.secure ? 'Secure' : ''} {c.same_site ?? ''}</span>
			</div>
		{/each}
		{#if !jarId && tab.col}
			<p class="mt-6 text-fg-subtle">This request uses no cookie jar (turned off for the request, its folder or the collection).</p>
		{:else if jarId}
			<div class="mb-1.5 mt-6 flex items-center">
				<span class="k-label flex-1">Cookie jar: {jarLabel}</span>
				{#if jar.length}<button class="text-[12px] text-fg-muted hover:text-delete" onclick={() => del()}>Clear all</button>{/if}
			</div>
			{#if !jar.length}<p class="py-1 text-fg-subtle">Empty.</p>{/if}
			{#each jar as c}
				<div class="group mono flex items-center gap-3 border-b border-line/50 py-1">
					<span class="w-[24%] shrink-0 break-all text-get">{c.name}</span>
					<span class="min-w-0 flex-1 break-all text-fg">{c.value}</span>
					<span class="shrink-0 text-[11px] text-fg-subtle">{c.domain}{c.path}{c.expires ? ` · ${c.expires}` : ''}</span>
					<button class="text-fg-subtle opacity-0 hover:text-delete group-hover:opacity-100" onclick={() => del(c)} title="Delete cookie"><Icon name="x" size={12} /></button>
				</div>
			{/each}
		{/if}
	{/if}
</div>

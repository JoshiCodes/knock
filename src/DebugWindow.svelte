<script lang="ts">
	import { Toaster } from '@joshicodes/cock';
	import AuthDebugView from '$lib/views/auth/AuthDebugView.svelte';
	import type { AuthDebug } from '$lib/types';

	let { id }: { id: string } = $props();

	// Snapshot handed over by the main window; it is removed once read.
	let data = $state<{ debug: AuthDebug; title: string } | null>(null);
	$effect(() => {
		const key = `knock.debug.${id}`;
		try {
			const raw = localStorage.getItem(key);
			if (raw) data = JSON.parse(raw);
			localStorage.removeItem(key);
		} catch {
			data = null;
		}
	});
</script>

<div class="flex h-full flex-col bg-panel text-fg">
	{#if data}
		<div class="k-label border-b border-line px-3 py-2">Auth debugger · {data.title}</div>
		<div class="min-h-0 flex-1"><AuthDebugView debug={data.debug} detached /></div>
	{:else}
		<p class="p-4 text-fg-muted">Nothing to show.</p>
	{/if}
</div>
<Toaster position="bottom-right" />

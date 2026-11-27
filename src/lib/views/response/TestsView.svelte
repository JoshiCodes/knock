<script lang="ts">
	import Icon from '$lib/ui/Icon.svelte';
	import type { Tab } from '$lib/state/workspace.svelte';

	let { tab }: { tab: Tab } = $props();
	let out = $derived(tab.result!.result.output);
</script>

<div class="k-scroll selectable h-full p-3 text-[12.5px]">
	{#if !out.asserts.length && !out.extracted.length}
		<p class="text-fg-subtle">No assertions or extract rules on this request. Add them in the request's Tests tab.</p>
	{/if}
	{#if out.asserts.length}
		<div class="k-label mb-1.5">Assertions</div>
		{#each out.asserts as a}
			<div class="flex items-start gap-2 border-b border-line/50 py-1.5">
				<Icon name={a.passed ? 'check' : 'x'} size={13} class="mt-0.5 {a.passed ? 'text-ok' : 'text-delete'}" />
				<div class="min-w-0 flex-1">
					<div class="text-fg">{a.label}</div>
					{#if !a.passed}
						<div class="mono mt-0.5 grid grid-cols-[70px_1fr] text-[12px]">
							<span class="text-fg-subtle">expected</span><span class="break-all text-fg">{a.expected}</span>
							<span class="text-fg-subtle">actual</span><span class="break-all text-delete">{a.actual}</span>
						</div>
					{/if}
				</div>
			</div>
		{/each}
	{/if}
	{#if out.extracted.length}
		<div class="k-label mb-1.5 mt-5">Extracted variables</div>
		{#each out.extracted as x}
			<div class="mono flex gap-3 border-b border-line/50 py-1">
				<span class="w-40 shrink-0 text-get">{x.var}</span>
				<span class="min-w-0 break-all {x.error ? 'text-delete' : x.value === null ? 'text-fg-subtle' : 'text-fg'}">{x.error ?? x.value ?? 'no match'}</span>
			</div>
		{/each}
	{/if}
</div>

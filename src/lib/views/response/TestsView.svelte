<script lang="ts">
	import Icon from '$lib/ui/Icon.svelte';
	import type { Tab } from '$lib/state/workspace.svelte';

	let { tab }: { tab: Tab } = $props();
	let out = $derived(tab.result!.result.output);
	let logs = $derived(out.logs ?? []);
	const LEVEL: Record<string, string> = { warn: 'text-post', error: 'text-delete' };
</script>

<div class="k-scroll selectable h-full p-3 text-[12.5px]">
	{#if !out.asserts.length && !out.extracted.length && !logs.length}
		<p class="text-fg-subtle">No assertions, extract rules or script tests on this request. Add them in the request's Tests and Scripts tabs.</p>
	{/if}
	{#if out.asserts.length}
		<div class="k-label mb-1.5">Assertions</div>
		{#each out.asserts as a}
			<div class="flex items-start gap-2 border-b border-line/50 py-1.5">
				<Icon name={a.passed ? 'check' : 'x'} size={13} class="mt-0.5 {a.passed ? 'text-ok' : 'text-delete'}" />
				<div class="min-w-0 flex-1">
					<div class="text-fg">{a.label}{#if a.script}<span class="ml-2 text-[11px] text-fg-subtle">script</span>{/if}</div>
					{#if !a.passed && a.script}
						<div class="mono mt-0.5 break-all text-[12px] text-delete">{a.actual}</div>
					{:else if !a.passed}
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
	{#if logs.length}
		<div class="k-label mb-1.5 mt-5">Console</div>
		{#each logs as l}
			<div class="mono flex gap-3 border-b border-line/50 py-1 text-[12px]">
				<span class="w-28 shrink-0 text-fg-subtle">{l.phase === 'pre' ? 'before send' : 'after response'}</span>
				<span class="min-w-0 whitespace-pre-wrap break-all {LEVEL[l.level] ?? 'text-fg'}">{l.message}</span>
			</div>
		{/each}
	{/if}
</div>

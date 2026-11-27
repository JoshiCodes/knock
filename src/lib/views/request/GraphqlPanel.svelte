<script lang="ts">
	import { Resizable, ResizablePanel, ResizableHandle } from '@joshicodes/cock';
	import CodeEditor from '$lib/editor/CodeEditor.svelte';
	import JsonBody from '$lib/json/JsonBody.svelte';
	import type { Tab } from '$lib/state/workspace.svelte';
	import { sendTab } from '$lib/send.svelte';
	import SchemaExplorer from '$lib/views/graphql/SchemaExplorer.svelte';
	import { gql } from '$lib/views/graphql/schema.svelte';

	let { tab }: { tab: Tab } = $props();
	let g = $derived(tab.draft!.graphql!);
	let showExplorer = $state(false);
	let schemaState = $derived(gql.forUrl(tab.draft!.url));

	let operations = $derived([...(g.query ?? '').matchAll(/\b(query|mutation|subscription)\s+(\w+)/g)].map((m) => m[2]));
</script>

<div class="flex h-full flex-col">
	<div class="flex shrink-0 items-center gap-2 border-b border-line px-3 py-1">
		<button class="rounded px-2 py-0.5 text-[12px] text-fg-muted hover:bg-hover hover:text-fg" onclick={() => gql.introspect(tab)}>
			{schemaState?.loading ? 'Fetching schema…' : schemaState?.schema ? 'Refresh schema' : 'Fetch schema'}
		</button>
		{#if schemaState?.schema}
			<button class="rounded px-2 py-0.5 text-[12px] {showExplorer ? 'text-strong' : 'text-fg-muted'} hover:bg-hover hover:text-fg" onclick={() => (showExplorer = !showExplorer)}>Explorer</button>
		{/if}
		{#if schemaState?.error}
			<span class="truncate text-[12px] text-delete" title={schemaState.error}>{schemaState.error}</span>
		{/if}
		<span class="flex-1"></span>
		{#if operations.length > 1}
			<span class="text-[12px] text-fg-subtle">Operation</span>
			<select class="k-field mono !w-auto !border-line !bg-input" bind:value={() => g.operation_name ?? '', (v) => (g.operation_name = v || undefined)}>
				<option value="">(first)</option>
				{#each operations as op}<option value={op}>{op}</option>{/each}
			</select>
		{/if}
	</div>
	<div class="flex min-h-0 flex-1">
		<div class="min-w-0 flex-1">
			<Resizable direction="vertical">
				<ResizablePanel size={62} min={20}>
					<CodeEditor bind:value={g.query} lang="graphql" onsubmit={() => sendTab(tab)} extra={schemaState?.extensions} />
				</ResizablePanel>
				<ResizableHandle />
				<ResizablePanel min={15}>
					<div class="flex h-full flex-col">
						<div class="k-label shrink-0 border-b border-line px-3 py-1.5">Variables</div>
						<div class="min-h-0 flex-1">
							<JsonBody bind:text={() => g.variables ?? '', (v) => (g.variables = v)} compact />
						</div>
					</div>
				</ResizablePanel>
			</Resizable>
		</div>
		{#if showExplorer && schemaState?.schema}
			<div class="w-72 shrink-0 border-l border-line">
				<SchemaExplorer schema={schemaState.schema} oninsert={(text) => (g.query = text)} />
			</div>
		{/if}
	</div>
</div>

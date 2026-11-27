<script lang="ts">
	import { DropdownMenu, MenuItem, MenuSeparator, Kbd } from '@joshicodes/cock';
	import CodeEditor from '$lib/editor/CodeEditor.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { METHODS, methodColor, mergeQuery, parseQuery, pathParamNames } from '$lib/request';
	import { sendTab, cancelTab } from '$lib/send.svelte';
	import type { Tab } from '$lib/state/workspace.svelte';
	import { ui } from '$lib/state/ui.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import type { EditorView } from '@codemirror/view';
	import { onPasteCurl } from '$lib/curl';

	let { tab }: { tab: Tab } = $props();
	let req = $derived(tab.draft!);
	let customMethod = $state('');
	let view: EditorView | undefined;
	let seenFocus = ui.focusUrlRequest;

	$effect(() => {
		if (ui.focusUrlRequest !== seenFocus) {
			seenFocus = ui.focusUrlRequest;
			view?.focus();
			view?.dispatch({ selection: { anchor: 0, head: view.state.doc.length } });
		}
	});

	function urlChanged(url: string) {
		req.params!.query = mergeQuery(parseQuery(url), req.params!.query);
		const names = pathParamNames(url);
		const next: Record<string, string> = {};
		for (const n of names) next[n] = req.params!.path[n] ?? '';
		req.params!.path = next;
	}

	function setMethod(m: string) {
		req.method = m.toUpperCase();
		if (['GET', 'HEAD'].includes(req.method) && req.body?.type !== 'none' && req.body?.content === '') req.body.type = 'none';
	}
</script>

<div class="flex shrink-0 items-center gap-2 border-b border-line px-3 py-2">
	{#if req.type === 'http'}
		<DropdownMenu label="Method" placement="bottom-start">
			{#snippet trigger(attrs)}
				<button {...attrs} class="mono flex h-8 w-[92px] items-center justify-between rounded border border-line bg-input px-2.5 text-[12.5px] font-bold {methodColor(req.method)} hover:border-border-strong">
					{req.method}
					<Icon name="chevron-down" size={12} class="text-fg-subtle" />
				</button>
			{/snippet}
			{#each METHODS as m}
				<MenuItem onselect={() => setMethod(m)}><span class="mono font-bold {methodColor(m)}">{m}</span></MenuItem>
			{/each}
			<MenuSeparator />
			<div class="px-2 py-1">
				<input
					class="k-field mono !border-line uppercase"
					placeholder="Other method"
					bind:value={customMethod}
					onkeydown={(e) => {
						e.stopPropagation();
						if (e.key === 'Enter' && customMethod.trim()) {
							setMethod(customMethod.trim());
							customMethod = '';
						}
					}}
				/>
			</div>
		</DropdownMenu>
	{:else}
		<span class="mono flex h-8 w-[92px] items-center rounded border border-line bg-input px-2.5 text-[12.5px] font-bold text-soft">{req.type === 'ws' ? 'WS' : 'GraphQL'}</span>
	{/if}

	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div
		class="flex h-8 min-w-0 flex-1 items-center rounded border border-line bg-input px-2.5 focus-within:border-cyan-deep"
		onpastecapture={(e) => onPasteCurl(e, tab)}
	>
		<CodeEditor
			bind:value={req.url}
			singleLine
			lang="text"
			placeholder={req.type === 'ws' ? 'wss://echo.example.com' : 'https://api.example.com/users or paste a cURL command'}
			class="w-full"
			onchange={urlChanged}
			onsubmit={() => (req.type === 'ws' ? (ui.sendRequest += 1) : sendTab(tab))}
			onview={(v) => (view = v)}
		/>
	</div>

	{#if req.type !== 'ws'}
		{#if tab.sending}
			<button class="flex h-8 items-center gap-2 rounded border border-line bg-hover px-4 font-bold text-strong hover:border-border-strong" onclick={() => cancelTab(tab)}>
				<Icon name="stop" size={12} />
				Cancel
			</button>
		{:else}
			<button class="flex h-8 items-center gap-2 rounded bg-accent px-4 font-bold text-accent-fg hover:bg-accent-hover" onclick={() => sendTab(tab)} title="Send (Ctrl+Enter)">
				Send
				<Kbd class="!border-accent-fg/25 !bg-transparent !text-accent-fg/80">Ctrl ⏎</Kbd>
			</button>
		{/if}
	{/if}
	<button class="grid size-8 place-items-center rounded text-fg-muted hover:bg-hover hover:text-fg" title="Generate code" onclick={() => dialogs.code(tab.col, tab.key)}>
		<Icon name="external" />
	</button>
</div>

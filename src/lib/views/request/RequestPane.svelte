<script lang="ts">
	import KeyValueTable from '$lib/ui/KeyValueTable.svelte';
	import CodeEditor from '$lib/editor/CodeEditor.svelte';
	import BodyPanel from './BodyPanel.svelte';
	import AuthPanel from '$lib/views/auth/AuthPanel.svelte';
	import RulesPanel from './RulesPanel.svelte';
	import ScriptsPanel from './ScriptsPanel.svelte';
	import SettingsPanel from './SettingsPanel.svelte';
	import GraphqlPanel from './GraphqlPanel.svelte';
	import InheritedHeaders from './InheritedHeaders.svelte';
	import { HEADER_NAMES, headerValues } from '$lib/headers';
	import { withQuery } from '$lib/request';
	import type { Tab } from '$lib/state/workspace.svelte';
	import type { KeyValue } from '$lib/types';

	let { tab }: { tab: Tab } = $props();
	let req = $derived(tab.draft!);

	type Section = 'params' | 'body' | 'query' | 'headers' | 'auth' | 'vars' | 'rules' | 'scripts' | 'settings' | 'docs';
	let section = $state<Section>((localStorage.getItem('knock.reqSection') as Section) ?? 'params');
	let headersBulk = $state(false);
	let paramsBulk = $state(false);

	$effect(() => {
		localStorage.setItem('knock.reqSection', section);
	});
	$effect(() => {
		if (req.type === 'graphql' && (section === 'params' || section === 'body')) section = 'query';
		if (req.type !== 'graphql' && section === 'query') section = 'params';
		if (req.type === 'ws' && (section === 'rules' || section === 'scripts')) section = 'params';
	});

	let pathRows = $derived<KeyValue[]>(Object.entries(req.params!.path).map(([name, value]) => ({ name, value })));
	let varRows = $state<KeyValue[]>([]);
	$effect(() => {
		varRows = Object.entries(req.vars ?? {}).map(([name, value]) => ({ name, value }));
	});

	const count = (n: number) => (n ? `${n}` : '');
	let sections = $derived.by(() => {
		const s: { id: Section; label: string; badge?: string }[] = [];
		if (req.type === 'graphql') s.push({ id: 'query', label: 'Query' });
		else {
			s.push({ id: 'params', label: 'Params', badge: count(req.params!.query.filter((q) => q.enabled !== false).length + Object.keys(req.params!.path).length) });
			if (req.type === 'http') s.push({ id: 'body', label: 'Body', badge: req.body?.type !== 'none' ? '•' : '' });
		}
		s.push(
			{ id: 'headers', label: 'Headers', badge: count(req.headers!.filter((h) => h.enabled !== false).length) },
			{ id: 'auth', label: 'Auth', badge: typeof req.auth === 'object' ? req.auth.type : req.auth === 'none' ? 'none' : '' },
			{ id: 'vars', label: 'Vars', badge: count(Object.keys(req.vars ?? {}).length) }
		);
		if (req.type !== 'ws') {
			s.push({ id: 'rules', label: 'Tests', badge: count((req.assert?.length ?? 0) + (req.extract?.length ?? 0)) });
			s.push({ id: 'scripts', label: 'Scripts', badge: req.scripts?.pre?.trim() || req.scripts?.post?.trim() ? '•' : '' });
		}
		s.push({ id: 'settings', label: 'Settings' }, { id: 'docs', label: 'Docs', badge: req.docs ? '•' : '' });
		return s;
	});
</script>

<div class="flex h-full min-h-0 flex-col">
	<nav class="flex h-9 shrink-0 items-stretch gap-0.5 overflow-x-auto border-b border-line px-2 [scrollbar-width:none]">
		{#each sections as s (s.id)}
			<button
				class="relative flex items-center gap-1.5 whitespace-nowrap px-2.5 {section === s.id ? 'text-strong' : 'text-fg-muted hover:text-fg'}"
				onclick={() => (section = s.id)}
			>
				{s.label}
				{#if s.badge}<span class="mono text-[10.5px] text-fg-subtle">{s.badge}</span>{/if}
				{#if section === s.id}<span class="absolute inset-x-2 bottom-0 h-0.5 bg-cyan"></span>{/if}
			</button>
		{/each}
	</nav>

	<div class="k-scroll min-h-0 flex-1">
		{#if section === 'params'}
			<div class="p-3">
				<div class="mb-1.5 flex items-center">
					<span class="k-label flex-1">Query parameters</span>
					<button class="text-[12px] text-fg-muted hover:text-fg" onclick={() => (paramsBulk = !paramsBulk)}>{paramsBulk ? 'Table' : 'Bulk edit'}</button>
				</div>
				<KeyValueTable bind:rows={req.params!.query} bind:bulk={paramsBulk} separator={'='} onchange={() => (req.url = withQuery(req.url, req.params!.query))} />
				{#if pathRows.length}
					<div class="k-label mb-1.5 mt-5">Path parameters</div>
					<KeyValueTable
						rows={pathRows}
						readonlyNames
						onchange={() => {
							for (const r of pathRows) req.params!.path[r.name] = r.value;
						}}
					/>
				{:else}
					<p class="mt-4 text-[12px] text-fg-subtle">Write <code class="mono text-soft">/users/:id</code> in the URL to get a path parameter.</p>
				{/if}
			</div>
		{:else if section === 'body'}
			<BodyPanel {tab} />
		{:else if section === 'query'}
			<GraphqlPanel {tab} />
		{:else if section === 'headers'}
			<div class="flex h-full flex-col p-3">
				<div class="mb-1.5 flex items-center">
					<span class="k-label flex-1">Headers</span>
					<button class="text-[12px] text-fg-muted hover:text-fg" onclick={() => (headersBulk = !headersBulk)}>{headersBulk ? 'Table' : 'Bulk edit'}</button>
				</div>
				<div class={headersBulk ? 'min-h-0 flex-1' : ''}>
					<KeyValueTable bind:rows={req.headers!} bind:bulk={headersBulk} nameSuggestions={HEADER_NAMES} valueSuggestions={headerValues} />
				</div>
				{#if !headersBulk}<InheritedHeaders {tab} />{/if}
				<p class="mt-4 text-[12px] text-fg-subtle">Headers for every request go into the collection or folder settings; a header here replaces one with the same name. The Auth tab shows the final request.</p>
			</div>
		{:else if section === 'auth'}
			<AuthPanel bind:auth={req.auth} {tab} level="request" />
		{:else if section === 'vars'}
			<div class="p-3">
				<div class="k-label mb-1.5">Request variables</div>
				<KeyValueTable
					bind:rows={varRows}
					onchange={() => {
						req.vars = Object.fromEntries(varRows.filter((r) => r.name).map((r) => [r.name, r.value]));
					}}
				/>
				<p class="mt-3 text-[12px] text-fg-subtle">Request variables win over folder, environment and collection variables. Runtime values set by extract rules win over these.</p>
			</div>
		{:else if section === 'rules'}
			<RulesPanel {tab} />
		{:else if section === 'scripts'}
			<ScriptsPanel {tab} />
		{:else if section === 'settings'}
			<SettingsPanel bind:settings={req.settings!} />
		{:else if section === 'docs'}
			<div class="h-full">
				<CodeEditor bind:value={() => req.docs ?? '', (v) => (req.docs = v || undefined)} lang="text" vars={false} lineNumbers={false} placeholder="Notes about this request, in Markdown" />
			</div>
		{/if}
	</div>
</div>

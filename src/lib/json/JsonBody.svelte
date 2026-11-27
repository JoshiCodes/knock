<script lang="ts">
	import { Modal, Button, toast } from '@joshicodes/cock';
	import CodeEditor from '$lib/editor/CodeEditor.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import JsonForm from './JsonForm.svelte';
	import { detectIndent, hasComments, parse, ParseError, serialize, type JNode } from './ast';
	import type { Schema } from './schema';
	import type { Tab } from '$lib/state/workspace.svelte';
	import { ui } from '$lib/state/ui.svelte';
	import { responseText } from '$lib/response';

	interface Props {
		text: string;
		jsonc?: boolean;
		tab?: Tab;
		/** Hide the schema and response helpers (used for GraphQL variables, WS messages). */
		compact?: boolean;
	}
	let { text = $bindable(), jsonc = $bindable(false), tab, compact = false }: Props = $props();

	let mode = $state<'form' | 'code'>((localStorage.getItem('knock.jsonMode') as 'form' | 'code') ?? 'form');
	let tree = $state<JNode | null>(null);
	let error = $state<ParseError | null>(null);
	let lastText: string | null = null;
	let allowCommentLoss = $state(false);

	$effect(() => {
		localStorage.setItem('knock.jsonMode', mode);
	});

	let seenToggle = ui.toggleJsonModeRequest;
	$effect(() => {
		if (ui.toggleJsonModeRequest !== seenToggle) {
			seenToggle = ui.toggleJsonModeRequest;
			mode = mode === 'form' ? 'code' : 'form';
		}
	});

	// Re-parse only when the text changed from outside the form.
	$effect(() => {
		const t = text ?? '';
		if (t === lastText) return;
		lastText = t;
		try {
			tree = parse(t, { comments: jsonc || hasComments(t) });
			error = null;
		} catch (e) {
			error = e instanceof ParseError ? e : new ParseError(String(e), 0, 1, 1);
		}
	});

	let commentsPresent = $derived(hasComments(text ?? ''));
	let formLocked = $derived(!!error || (commentsPresent && !allowCommentLoss));

	function fromForm() {
		const next = serialize(tree, detectIndent(text ?? ''));
		lastText = next;
		text = next;
	}

	function format(indent: string) {
		try {
			const t = parse(text ?? '', { comments: true });
			const next = serialize(t, indent);
			text = next;
		} catch (e) {
			toast.error('Cannot format invalid JSON', { description: String((e as Error).message) });
		}
	}

	function fromResponse() {
		const body = tab ? responseText(tab) : null;
		if (!body) return toast.info('Send the request first; the last response is used.');
		try {
			const t = parse(body);
			text = serialize(t, '  ');
		} catch {
			toast.error('The last response is not JSON');
		}
	}

	// ------------------------------------------------------------ schema

	let schemaOpen = $state(false);
	let schemaText = $state('');
	let schema = $derived.by((): Schema | null => {
		const s = tab?.draft?.schema;
		return s && typeof s === 'object' && !Array.isArray(s) ? (s as Schema) : null;
	});

	function openSchema() {
		schemaText = schema ? JSON.stringify(schema, null, 2) : '';
		schemaOpen = true;
	}

	function saveSchema() {
		if (!tab?.draft) return;
		if (!schemaText.trim()) {
			tab.draft.schema = undefined;
			schemaOpen = false;
			return;
		}
		try {
			const s = JSON.parse(schemaText);
			tab.draft.schema = s;
			schemaOpen = false;
		} catch (e) {
			toast.error('Schema is not valid JSON', { description: (e as Error).message });
		}
	}
</script>

<div class="flex h-full flex-col">
	<div class="flex shrink-0 items-center gap-1 border-b border-line px-3 py-1">
		<div class="flex rounded border border-line p-0.5" role="radiogroup" aria-label="Editor">
			<button role="radio" aria-checked={mode === 'form'} class="rounded-sm px-2 py-0.5 text-[12px] {mode === 'form' ? 'bg-hover text-strong' : 'text-fg-muted hover:text-fg'}" onclick={() => (mode = 'form')}>Form</button>
			<button role="radio" aria-checked={mode === 'code'} class="rounded-sm px-2 py-0.5 text-[12px] {mode === 'code' ? 'bg-hover text-strong' : 'text-fg-muted hover:text-fg'}" onclick={() => (mode = 'code')}>Code</button>
		</div>
		<span class="ml-1 text-[11px] text-fg-subtle">Ctrl+Shift+J</span>
		<span class="flex-1"></span>
		{#if mode === 'code'}
			<label class="flex items-center gap-1.5 px-1.5 text-[12px] text-fg-muted" title="Allow // and /* */ comments; they are stripped before sending">
				<input type="checkbox" class="size-3.5 accent-[var(--knock-cyan)]" bind:checked={jsonc} /> Comments
			</label>
			<button class="rounded px-2 py-0.5 text-[12px] text-fg-muted hover:bg-hover hover:text-fg" onclick={() => format('  ')}>Format</button>
			<button class="rounded px-2 py-0.5 text-[12px] text-fg-muted hover:bg-hover hover:text-fg" onclick={() => format('')}>Minify</button>
		{/if}
		{#if !compact}
			<button class="rounded px-2 py-0.5 text-[12px] text-fg-muted hover:bg-hover hover:text-fg" onclick={fromResponse} title="Use the last response as body">From response</button>
			<button class="flex items-center gap-1 rounded px-2 py-0.5 text-[12px] {schema ? 'text-accent' : 'text-fg-muted'} hover:bg-hover hover:text-fg" onclick={openSchema}>
				Schema{#if schema}<Icon name="check" size={11} />{/if}
			</button>
		{/if}
	</div>

	<div class="relative min-h-0 flex-1">
		{#if mode === 'code'}
			<CodeEditor bind:value={text} lang={jsonc ? 'jsonc' : 'json'} {jsonc} onsubmit={() => (ui.sendRequest += 1)} />
		{:else if formLocked}
			<div class="p-4">
				{#if error}
					<p class="text-delete">The body is not valid JSON: {error.message}.</p>
					<p class="mt-1 text-fg-muted">Fix it in the code view; the form comes back as soon as it parses.</p>
					<button class="mt-3 rounded border border-line bg-input px-3 py-1.5 hover:border-border-strong" onclick={() => (mode = 'code')}>Open code view</button>
				{:else}
					<p class="text-fg">This body has comments.</p>
					<p class="mt-1 text-fg-muted">The form cannot keep comments. Editing here removes them from the text.</p>
					<div class="mt-3 flex gap-2">
						<button class="rounded border border-line bg-input px-3 py-1.5 hover:border-border-strong" onclick={() => (mode = 'code')}>Keep comments, use code view</button>
						<button class="rounded px-3 py-1.5 text-fg-muted hover:text-fg" onclick={() => (allowCommentLoss = true)}>Edit in form anyway</button>
					</div>
				{/if}
			</div>
			{#if error}
				<div class="pointer-events-none absolute inset-0 top-28 opacity-30">
					<div class="mono whitespace-pre p-4 text-[12px] text-fg-subtle">{(text ?? '').slice(0, 2000)}</div>
				</div>
			{/if}
		{:else}
			<div class="k-scroll h-full">
				<JsonForm bind:root={tree} {schema} onchange={fromForm} />
			</div>
		{/if}
	</div>
</div>

<Modal bind:open={schemaOpen} title="Body schema" description="Paste a JSON Schema (or an OpenAPI schema object). The form then suggests fields, marks required ones, offers enums and validates while you type." size="lg">
	<div class="h-[50vh] rounded border border-line">
		<CodeEditor bind:value={schemaText} lang="json" vars={false} />
	</div>
	{#snippet footer()}
		<div class="flex w-full items-center gap-2">
			{#if schema}<Button variant="ghost" onclick={() => ((schemaText = ''), saveSchema())}>Remove schema</Button>{/if}
			<span class="flex-1"></span>
			<Button variant="ghost" onclick={() => (schemaOpen = false)}>Cancel</Button>
			<Button onclick={saveSchema}>Use schema</Button>
		</div>
	{/snippet}
</Modal>

<script lang="ts">
	import { ContextMenu, DropdownMenu, MenuItem, MenuSeparator, Popover, Switch, toast } from '@joshicodes/cock';
	import Icon from '$lib/ui/Icon.svelte';
	import VarInput from '$lib/ui/VarInput.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import {
		KINDS,
		clone,
		convert,
		empty,
		fromValue,
		nid,
		parse,
		pathTo,
		serialize,
		type JEntry,
		type JNode,
		type Kind
	} from './ast';
	import { SchemaCtx, validate, type Schema } from './schema';

	interface Props {
		root: JNode | null;
		schema?: Schema | null;
		onchange: () => void;
	}
	let { root = $bindable(), schema = null, onchange }: Props = $props();

	let collapsed = $state(new Set<number>());
	let ctx = $derived(schema ? new SchemaCtx(schema) : null);
	let issues = $derived(ctx && root ? validate(ctx, root) : null);

	interface Row {
		node: JNode;
		entry: JEntry | null;
		parent: JNode | null;
		index: number;
		depth: number;
		schema: Schema | undefined;
	}

	let rows = $derived.by(() => {
		const out: Row[] = [];
		const walk = (node: JNode, entry: JEntry | null, parent: JNode | null, index: number, depth: number, s: Schema | undefined) => {
			out.push({ node, entry, parent, index, depth, schema: s });
			if (collapsed.has(node.id)) return;
			if (node.kind === 'object') node.entries.forEach((e, i) => walk(e.value, e, node, i, depth + 1, ctx?.child(s, e.key)));
			else if (node.kind === 'array') node.items.forEach((it, i) => walk(it, null, node, i, depth + 1, ctx?.child(s, i)));
		};
		if (root) walk(root, null, null, 0, 0, ctx?.resolve(ctx.root));
		return out;
	});

	function changed() {
		onchange();
	}

	function replaceNode(r: Row, next: JNode) {
		if (!r.parent) root = next;
		else if (r.parent.kind === 'object') r.parent.entries[r.index].value = next;
		else if (r.parent.kind === 'array') r.parent.items[r.index] = next;
		changed();
	}

	async function setKind(r: Row, kind: Kind) {
		const res = convert(r.node, kind);
		if (res.loss && !(await dialogs.confirm('Change type?', res.loss, 'Change anyway'))) return;
		replaceNode(r, res.node);
	}

	let focusId = $state<number | null>(null);
	function focusKey(node: HTMLElement, id: number) {
		if (focusId === id) {
			queueMicrotask(() => node.querySelector('input')?.focus());
			focusId = null;
		}
	}

	function insertAfter(r: Row, kind: Kind = 'string', key = '') {
		if (!r.parent) return addChild(r, kind, key);
		const node = empty(kind);
		if (r.parent.kind === 'object') {
			const entry = { id: nid(), key, value: node };
			r.parent.entries.splice(r.index + 1, 0, entry);
		} else if (r.parent.kind === 'array') {
			r.parent.items.splice(r.index + 1, 0, node);
		}
		focusId = node.id;
		changed();
	}

	function addChild(r: Row, kind: Kind = 'string', key = '', value?: JNode) {
		const node = value ?? empty(kind);
		if (r.node.kind === 'object') r.node.entries.push({ id: nid(), key, value: node });
		else if (r.node.kind === 'array') r.node.items.push(node);
		else return;
		collapsed.delete(r.node.id);
		collapsed = new Set(collapsed);
		focusId = node.id;
		changed();
	}

	function addSuggested(r: Row, key: string) {
		const s = ctx?.child(r.schema, key);
		addChild(r, 'string', key, fromValue(ctx?.sample(s) ?? ''));
	}

	function duplicate(r: Row) {
		if (!r.parent) return;
		const copy = clone(r.node);
		if (r.parent.kind === 'object') r.parent.entries.splice(r.index + 1, 0, { id: nid(), key: r.entry!.key, value: copy });
		else if (r.parent.kind === 'array') r.parent.items.splice(r.index + 1, 0, copy);
		changed();
	}

	function remove(r: Row) {
		if (!r.parent) {
			root = null;
		} else if (r.parent.kind === 'object') r.parent.entries.splice(r.index, 1);
		else if (r.parent.kind === 'array') r.parent.items.splice(r.index, 1);
		changed();
	}

	async function pasteChild(r: Row) {
		const text = await navigator.clipboard.readText().catch(() => '');
		let node: JNode | null = null;
		try {
			node = parse(text, { comments: true });
		} catch {
			node = text ? { id: nid(), kind: 'string', value: text } : null;
		}
		if (!node) return;
		const target = r.node.kind === 'object' || r.node.kind === 'array' ? r : null;
		if (!target) {
			replaceNode(r, { ...node, id: r.node.id });
			return;
		}
		if (r.node.kind === 'object' && node.kind === 'object') {
			// Merge keys into the object instead of nesting it under an empty key.
			for (const e of node.entries) r.node.entries.push(e);
			changed();
			return;
		}
		addChild(r, 'string', r.node.kind === 'object' ? 'pasted' : '', node);
	}

	function copy(text: string) {
		navigator.clipboard.writeText(text);
		toast.success('Copied');
	}

	// -------------------------------------------------------------- drag

	let drag = $state<Row | null>(null);
	let dropTarget = $state<{ id: number; after: boolean } | null>(null);

	function onDrop(r: Row) {
		const d = drag;
		const t = dropTarget;
		drag = null;
		dropTarget = null;
		if (!d || !t || !d.parent || d.parent !== r.parent || d.node.id === r.node.id) return;
		const list: unknown[] = d.parent.kind === 'object' ? d.parent.entries : d.parent.kind === 'array' ? d.parent.items : [];
		const [moved] = list.splice(d.index, 1);
		let to = list.indexOf(r.parent!.kind === 'object' ? r.entry : r.node);
		if (t.after) to += 1;
		list.splice(to, 0, moved);
		changed();
	}

	// -------------------------------------------------------------- display

	function summary(n: JNode) {
		if (n.kind === 'object') return `${n.entries.length} ${n.entries.length === 1 ? 'key' : 'keys'}`;
		if (n.kind === 'array') return `${n.items.length} ${n.items.length === 1 ? 'item' : 'items'}`;
		return '';
	}

	function enumOf(r: Row): unknown[] | null {
		const s = ctx?.resolve(r.schema);
		return s?.enum?.length ? s.enum : null;
	}

	function suggestions(r: Row): string[] {
		if (!ctx || r.node.kind !== 'object') return [];
		const have = new Set(r.node.entries.map((e) => e.key));
		return Object.keys(ctx.properties(r.schema)).filter((k) => !have.has(k));
	}

	function requiredKeys(r: Row): Set<string> {
		const s = r.parent ? ctx?.resolve(rows.find((x) => x.node === r.parent)?.schema) : undefined;
		return new Set(s?.required ?? []);
	}

	let menuRow = $state<Row | null>(null);

	const KEY_W = 230;
	// Type glyphs use the code view's syntax colours, so form and code read alike.
	const GLYPH: Record<Kind, { g: string; cls: string }> = {
		string: { g: '"', cls: 'text-ok' },
		number: { g: '#', cls: 'text-post' },
		boolean: { g: '?', cls: 'text-put' },
		null: { g: '∅', cls: 'text-put' },
		object: { g: '{}', cls: 'text-soft' },
		array: { g: '[]', cls: 'text-soft' },
		variable: { g: '{{}}', cls: 'text-get' }
	};
	let popoverOpen = $state<Record<number, boolean>>({});
</script>

{#if !root}
	<div class="flex flex-col items-start gap-2 p-4">
		<p class="text-fg-muted">The body is empty. Start with</p>
		<div class="flex gap-2">
			<button class="rounded border border-line bg-input px-3 py-1.5 hover:border-border-strong" onclick={() => ((root = empty('object')), changed())}>an object <span class="mono text-fg-subtle">{'{ }'}</span></button>
			<button class="rounded border border-line bg-input px-3 py-1.5 hover:border-border-strong" onclick={() => ((root = empty('array')), changed())}>an array <span class="mono text-fg-subtle">[ ]</span></button>
			{#if ctx}
				<button class="rounded border border-line bg-input px-3 py-1.5 hover:border-border-strong" onclick={() => ((root = fromValue(ctx!.sample(ctx!.root))), changed())}>the schema sample</button>
			{/if}
		</div>
	</div>
{:else}
	<ContextMenu label="Field actions" class="min-h-full pb-10">
		{#snippet children()}
			<div class="py-1 text-[12.5px]" role="tree">
				{#each rows as r (r.node.id)}
					{@const n = r.node}
					{@const errs = issues?.nodes.get(n.id)}
					{@const missing = issues?.missing.get(n.id)}
					{@const isContainer = n.kind === 'object' || n.kind === 'array'}
					{@const en = enumOf(r)}
					<div
						role="treeitem"
						aria-selected="false"
						tabindex="-1"
						class="group relative flex min-h-[30px] items-center gap-1.5 pr-2 hover:bg-hover/40 {dropTarget?.id === n.id ? (dropTarget.after ? 'shadow-[inset_0_-2px_0_var(--knock-cyan)]' : 'shadow-[inset_0_2px_0_var(--knock-cyan)]') : ''}"
						use:focusKey={n.id}
						oncontextmenu={() => (menuRow = r)}
						ondragover={(e) => {
							if (!drag || drag.parent !== r.parent || drag === r) return;
							e.preventDefault();
							const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
							dropTarget = { id: n.id, after: e.clientY > rect.top + rect.height / 2 };
						}}
						ondrop={(e) => {
							e.preventDefault();
							onDrop(r);
						}}
						>
						<!-- Key column: fixed width; the nesting lives inside it so types and values line up. -->
						<div class="flex shrink-0 items-center" style:width="{KEY_W}px" style:padding-left="{4 + r.depth * 16}px">
							{#if r.parent}
								<span
									class="grid w-3.5 shrink-0 cursor-grab place-items-center text-fg-subtle opacity-0 group-hover:opacity-100"
									draggable="true"
									role="button"
									tabindex="-1"
									title="Drag to reorder"
									ondragstart={() => (drag = r)}
									ondragend={() => {
										drag = null;
										dropTarget = null;
									}}><Icon name="grip" size={12} /></span
								>
							{:else}
								<span class="w-3.5 shrink-0"></span>
							{/if}
							{#if isContainer}
								<button
									class="grid size-4 shrink-0 place-items-center text-fg-subtle hover:text-fg"
									onclick={() => {
										if (collapsed.has(n.id)) collapsed.delete(n.id);
										else collapsed.add(n.id);
										collapsed = new Set(collapsed);
									}}
									aria-label={collapsed.has(n.id) ? 'Expand' : 'Collapse'}
								>
									<Icon name={collapsed.has(n.id) ? 'chevron-right' : 'chevron-down'} size={12} />
								</button>
							{:else}
								<span class="w-4 shrink-0"></span>
							{/if}
							{#if r.entry}
								<VarInput boxed
									value={r.entry.key}
									placeholder="key"
									suggestions={r.parent && ctx ? suggestions(rows.find((x) => x.node === r.parent)!) : []}
									oninput={(v) => {
										r.entry!.key = v;
										changed();
									}}
								/>
								{#if requiredKeys(r).has(r.entry.key)}<span class="px-0.5 text-delete" title="required">*</span>{/if}
							{:else if r.parent}
								<span class="mono px-[7px] text-fg-subtle">{r.index}</span>
							{:else}
								<span class="k-label px-[7px]">root</span>
							{/if}
						</div>

						<DropdownMenu label="Type" placement="bottom-start">
							{#snippet trigger(attrs)}
								<button
									{...attrs}
									class="mono grid h-6 w-9 shrink-0 place-items-center rounded-sm border border-transparent text-[12px] font-bold {GLYPH[n.kind].cls} hover:border-line hover:bg-input"
									title="{n.kind}, click to change"
								>{GLYPH[n.kind].g}</button>
							{/snippet}
							{#each KINDS as k}
								<MenuItem onselect={() => setKind(r, k)}>
									{#snippet icon()}<span class="mono w-6 text-center text-[12px] font-bold {GLYPH[k].cls}">{GLYPH[k].g}</span>{/snippet}
									{k}
								</MenuItem>
							{/each}
						</DropdownMenu>

						<!-- value -->
						<div class="flex min-w-0 flex-1 items-center gap-1">
							{#if en && (n.kind === 'string' || n.kind === 'number' || n.kind === 'boolean')}
								<select
									class="k-field mono"
									value={JSON.stringify(n.kind === 'string' ? n.value : n.kind === 'number' ? Number(n.raw) : n.value)}
									onchange={(e) => replaceNode(r, { ...fromValue(JSON.parse((e.currentTarget as HTMLSelectElement).value)), id: n.id })}
								>
									{#each en as opt}<option value={JSON.stringify(opt)}>{typeof opt === 'string' ? opt : JSON.stringify(opt)}</option>{/each}
								</select>
							{:else if n.kind === 'string'}
								{#if n.value.includes('\n') || n.value.length > 160}
									<Popover bind:open={() => !!popoverOpen[n.id], (v) => (popoverOpen[n.id] = v)} placement="bottom-start">
										{#snippet trigger(attrs)}
											<button {...attrs} class="mono flex min-w-0 flex-1 items-center gap-1.5 rounded px-[7px] py-[5px] text-left text-soft hover:bg-input">
												<span class="truncate">{n.value.split('\n')[0]}</span>
												<span class="shrink-0 text-[11px] text-fg-subtle">{n.value.split('\n').length} lines</span>
											</button>
										{/snippet}
										<textarea
											class="k-field mono h-64 w-[560px] resize !border-line !bg-input leading-relaxed"
											value={n.value}
											oninput={(e) => {
												n.value = (e.currentTarget as HTMLTextAreaElement).value;
												changed();
											}}
										></textarea>
									</Popover>
								{:else}
									<VarInput boxed
										value={n.value}
										placeholder="text"
										oninput={(v) => {
											n.value = v;
											changed();
										}}
										onkeydown={(e) => {
											if (e.key === 'Enter' && e.shiftKey) {
												e.preventDefault();
												n.value += '\n';
												popoverOpen[n.id] = true;
												changed();
											} else if (e.key === 'Enter' && !e.ctrlKey) {
												e.preventDefault();
												insertAfter(r);
											}
										}}
									/>
									<button class="px-1 text-fg-subtle opacity-0 hover:text-fg group-hover:opacity-100" title="Multi-line (Shift+Enter)" onclick={() => ((n.value += '\n'), (popoverOpen[n.id] = true), changed())}>
										<Icon name="wrap" size={12} />
									</button>
								{/if}
							{:else if n.kind === 'number'}
								<input
									class="k-field mono {/^-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?$/.test(n.raw) ? '' : '!border-delete'}"
									value={n.raw}
									inputmode="decimal"
									spellcheck="false"
									oninput={(e) => {
										n.raw = (e.currentTarget as HTMLInputElement).value.trim();
										changed();
									}}
									onkeydown={(e) => {
										if (e.key === 'Enter' && !e.ctrlKey) insertAfter(r);
									}}
								/>
								{#if /^-?\d{16,}$/.test(n.raw) && !Number.isSafeInteger(Number(n.raw))}
									<span class="shrink-0 text-[11px] text-fg-subtle" title="Kept as written, never rounded">exact</span>
								{/if}
							{:else if n.kind === 'boolean'}
								<div class="px-[7px]">
									<Switch size="sm" checked={n.value} onchange={(v) => ((n.value = v), changed())} aria-label="Value">{n.value ? 'true' : 'false'}</Switch>
								</div>
							{:else if n.kind === 'null'}
								<span class="mono px-[7px] text-fg-subtle">null</span>
							{:else if n.kind === 'variable'}
								<VarInput boxed
									value={`{{${n.name}}}`}
									oninput={(v) => {
										const m = /^\{\{\s*(.*?)\s*\}?\}?$/.exec(v);
										n.name = (m ? m[1] : v).replace(/[{}]/g, '');
										changed();
									}}
								/>
								<span class="shrink-0 text-[11px] text-fg-subtle" title="Inserted without quotes">raw</span>
							{:else}
								<span class="px-[7px] text-fg-subtle">{summary(n)}</span>
								{#if missing?.length}
									<span class="text-[11px] text-post">missing {missing.join(', ')}</span>
								{/if}
							{/if}
						</div>

						{#if errs}
							<span class="shrink-0 text-[11px] text-delete" title={errs.join('\n')}><Icon name="alert" size={12} /></span>
						{/if}

						<div class="pointer-events-none absolute right-1 top-1/2 flex -translate-y-1/2 items-center rounded-sm bg-panel opacity-0 shadow-[-14px_0_12px_var(--k-panel)] group-focus-within:pointer-events-auto group-focus-within:opacity-100 group-hover:pointer-events-auto group-hover:opacity-100">
							{#if isContainer}
								<button class="grid size-6 place-items-center rounded text-fg-subtle hover:bg-hover hover:text-fg" title={n.kind === 'object' ? 'Add field' : 'Add item'} onclick={() => addChild(r)}>
									<Icon name="plus" size={12} />
								</button>
							{:else if r.parent}
								<button class="grid size-6 place-items-center rounded text-fg-subtle hover:bg-hover hover:text-fg" title="Add after" onclick={() => insertAfter(r)}>
									<Icon name="plus" size={12} />
								</button>
							{/if}
							{#if r.parent}
								<button class="grid size-6 place-items-center rounded text-fg-subtle hover:bg-hover hover:text-fg" title="Duplicate" onclick={() => duplicate(r)}>
									<Icon name="copy" size={12} />
								</button>
							{/if}
							<button class="grid size-6 place-items-center rounded text-fg-subtle hover:bg-hover hover:text-delete" title="Delete" onclick={() => remove(r)}>
								<Icon name="trash" size={12} />
							</button>
						</div>
					</div>
					{#if isContainer && !collapsed.has(n.id) && n.kind === 'object' && ctx && suggestions(r).length}
						<div class="flex flex-wrap items-center gap-1 py-1" style:padding-left="{KEY_W + 50}px">
							<span class="text-[11px] text-fg-subtle">Schema:</span>
							{#each suggestions(r) as key}
								{@const req = ctx.resolve(r.schema)?.required?.includes(key)}
								<button class="mono rounded border border-dashed border-line px-1.5 py-0.5 text-[11px] {req ? 'text-post' : 'text-fg-muted'} hover:border-border-strong hover:text-fg" onclick={() => addSuggested(r, key)} title={ctx.child(r.schema, key)?.description ?? ''}>
									+ {key}
								</button>
							{/each}
						</div>
					{/if}
				{/each}
			</div>
		{/snippet}
		{#snippet menu()}
			{#if menuRow}
				{@const r = menuRow}
				{#if r.node.kind === 'object' || r.node.kind === 'array'}
					<MenuItem onselect={() => addChild(r)}>Add {r.node.kind === 'object' ? 'field' : 'item'}</MenuItem>
					<MenuItem onselect={() => pasteChild(r)}>Paste as child</MenuItem>
				{:else}
					<MenuItem onselect={() => pasteChild(r)}>Paste over value</MenuItem>
				{/if}
				{#if r.parent}
					<MenuItem onselect={() => insertAfter(r)}>Insert after</MenuItem>
					<MenuItem onselect={() => duplicate(r)}>Duplicate</MenuItem>
				{/if}
				<MenuSeparator />
				<MenuItem onselect={() => copy(serialize(r.node, '  '))}>Copy value</MenuItem>
				<MenuItem onselect={() => root && copy(pathTo(root, r.node.id) ?? '$')}>Copy path</MenuItem>
				<MenuSeparator />
				<MenuItem variant="danger" onselect={() => remove(r)}>Delete</MenuItem>
			{/if}
		{/snippet}
	</ContextMenu>
{/if}

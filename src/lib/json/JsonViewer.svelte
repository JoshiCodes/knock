<script lang="ts">
	import Icon from '$lib/ui/Icon.svelte';
	import { toast } from '@joshicodes/cock';
	import { pathTo, serialize, type JNode } from './ast';

	interface Props {
		root: JNode;
		/** Text search; matching rows are revealed and highlighted. */
		search?: string;
		onuse?: (node: JNode) => void;
		/** Chaining helpers, offered only where the path is meaningful (the full response). */
		onextract?: (path: string, key: string | null) => void;
		onassert?: (path: string, node: JNode) => void;
		ondecode?: (token: string) => void;
	}
	let { root, search = '', onuse, onextract, onassert, ondecode }: Props = $props();

	const isJwt = (n: JNode) => n.kind === 'string' && /^eyJ[\w-]+\.[\w-]+\.[\w-]*$/.test(n.value);

	const ROW = 22;
	let collapsed = $state(new Set<number>());
	let scrollTop = $state(0);
	let height = $state(400);
	let scroller: HTMLDivElement | undefined = $state();
	let selected = $state<number | null>(null);

	// Big documents start with everything below depth 2 collapsed.
	$effect(() => {
		root;
		const next = new Set<number>();
		let count = 0;
		const walk = (n: JNode, depth: number) => {
			count++;
			const kids = n.kind === 'object' ? n.entries.map((e) => e.value) : n.kind === 'array' ? n.items : [];
			if (depth >= 2 && kids.length && count > 2000) next.add(n.id);
			for (const k of kids) walk(k, depth + 1);
		};
		walk(root, 0);
		collapsed = next;
	});

	interface Row {
		node: JNode;
		key: string | null;
		index: number | null;
		depth: number;
		closing?: boolean;
	}

	let matches = $derived.by(() => {
		const q = search.trim().toLowerCase();
		const hits = new Set<number>();
		const ancestors = new Set<number>();
		if (!q) return { hits, ancestors };
		const walk = (n: JNode, key: string | null): boolean => {
			let found = false;
			if (key !== null && key.toLowerCase().includes(q)) found = true;
			if ((n.kind === 'string' && n.value.toLowerCase().includes(q)) || (n.kind === 'number' && n.raw.includes(q)) || (n.kind === 'boolean' && String(n.value) === q) || (n.kind === 'null' && q === 'null')) found = true;
			if (found) hits.add(n.id);
			let childFound = false;
			if (n.kind === 'object') for (const e of n.entries) childFound = walk(e.value, e.key) || childFound;
			else if (n.kind === 'array') n.items.forEach((it) => (childFound = walk(it, null) || childFound));
			if (childFound) ancestors.add(n.id);
			return found || childFound;
		};
		walk(root, null);
		return { hits, ancestors };
	});

	let rows = $derived.by(() => {
		const out: Row[] = [];
		const searching = matches.hits.size > 0;
		const walk = (n: JNode, key: string | null, index: number | null, depth: number) => {
			out.push({ node: n, key, index, depth });
			const open = searching ? matches.ancestors.has(n.id) || !collapsed.has(n.id) : !collapsed.has(n.id);
			if (n.kind === 'object' && open && n.entries.length) {
				for (const e of n.entries) walk(e.value, e.key, null, depth + 1);
				out.push({ node: n, key: null, index: null, depth, closing: true });
			} else if (n.kind === 'array' && open && n.items.length) {
				n.items.forEach((it, i) => walk(it, null, i, depth + 1));
				out.push({ node: n, key: null, index: null, depth, closing: true });
			}
		};
		walk(root, null, null, 0);
		return out;
	});

	let first = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 20));
	let last = $derived(Math.min(rows.length, Math.ceil((scrollTop + height) / ROW) + 20));

	let hitRows = $derived(rows.map((r, i) => (!r.closing && matches.hits.has(r.node.id) ? i : -1)).filter((i) => i >= 0));
	let hitCursor = $state(0);
	export function nextHit(dir = 1) {
		if (!hitRows.length || !scroller) return;
		hitCursor = (hitCursor + dir + hitRows.length) % hitRows.length;
		const i = hitRows[hitCursor];
		scroller.scrollTop = Math.max(0, i * ROW - height / 2);
		selected = rows[i].node.id;
	}
	export function hitCount() {
		return hitRows.length;
	}

	function toggle(n: JNode) {
		const next = new Set(collapsed);
		if (next.has(n.id)) next.delete(n.id);
		else next.add(n.id);
		collapsed = next;
	}

	export function expandAll(open: boolean) {
		const next = new Set<number>();
		if (!open) {
			const walk = (n: JNode, depth: number) => {
				if ((n.kind === 'object' || n.kind === 'array') && depth > 0) next.add(n.id);
				const kids = n.kind === 'object' ? n.entries.map((e) => e.value) : n.kind === 'array' ? n.items : [];
				for (const k of kids) walk(k, depth + 1);
			};
			walk(root, 0);
		}
		collapsed = next;
	}

	function preview(n: JNode): string {
		if (n.kind === 'object') return `{ ${n.entries.length} }`;
		if (n.kind === 'array') return `[ ${n.items.length} ]`;
		return '';
	}

	function copyPath(n: JNode) {
		navigator.clipboard.writeText(pathTo(root, n.id) ?? '$');
		toast.success('Path copied');
	}
	function copyValue(n: JNode) {
		navigator.clipboard.writeText(n.kind === 'string' ? n.value : serialize(n, '  '));
		toast.success('Value copied');
	}

	const valueClass: Record<string, string> = {
		string: 'text-ok',
		number: 'text-post',
		boolean: 'text-put',
		null: 'text-put',
		variable: 'text-get'
	};
</script>

<div
	bind:this={scroller}
	bind:clientHeight={height}
	class="k-scroll mono h-full text-[12.5px]"
	onscroll={(e) => (scrollTop = (e.currentTarget as HTMLElement).scrollTop)}
>
	<div style:height="{rows.length * ROW}px" class="relative">
		{#each rows.slice(first, last) as r, i (first + i)}
			{@const n = r.node}
			{@const hit = !r.closing && matches.hits.has(n.id)}
			<!-- svelte-ignore a11y_click_events_have_key_events -->
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div
				class="group absolute inset-x-0 flex items-center whitespace-nowrap pr-2 {selected === n.id && !r.closing ? 'bg-hover' : 'hover:bg-hover/40'}"
				style:top="{(first + i) * ROW}px"
				style:height="{ROW}px"
				style:padding-left="{8 + r.depth * 16}px"
				onclick={() => {
					if (r.closing) return;
					selected = n.id;
					if (n.kind === 'object' || n.kind === 'array') toggle(n);
				}}
			>
				{#if r.closing}
					<span class="pl-4 text-fg-subtle">{n.kind === 'object' ? '}' : ']'}</span>
				{:else}
					{#if n.kind === 'object' || n.kind === 'array'}
						<Icon name={collapsed.has(n.id) && !matches.ancestors.has(n.id) ? 'chevron-right' : 'chevron-down'} size={11} class="mr-1 text-fg-subtle" />
					{:else}
						<span class="mr-1 w-[11px]"></span>
					{/if}
					{#if r.key !== null}
						<span class="text-get {hit ? 'bg-post/25' : ''}">"{r.key}"</span><span class="text-fg-subtle">:&nbsp;</span>
					{:else if r.index !== null}
						<span class="text-fg-subtle">{r.index}:&nbsp;</span>
					{/if}
					{#if n.kind === 'object' || n.kind === 'array'}
						<span class="text-fg-subtle">{collapsed.has(n.id) && !matches.ancestors.has(n.id) ? preview(n) : n.kind === 'object' ? '{' : '['}</span>
					{:else}
						<span class="truncate {valueClass[n.kind]} {hit ? 'bg-post/25' : ''}">{serialize(n, '')}</span>
					{/if}
					<span class="ml-auto hidden shrink-0 items-center gap-2 pl-3 font-sans text-[11px] group-hover:flex">
						<button class="text-fg-subtle hover:text-fg" onclick={(e) => (e.stopPropagation(), copyPath(n))}>path</button>
						<button class="text-fg-subtle hover:text-fg" onclick={(e) => (e.stopPropagation(), copyValue(n))}>copy</button>
						{#if ondecode && isJwt(n) && n.kind === 'string'}
							<button class="text-accent hover:underline" onclick={(e) => (e.stopPropagation(), ondecode(n.value))}>decode</button>
						{/if}
						{#if onextract && r.depth > 0}
							<button class="text-fg-subtle hover:text-fg" title="Store this value in a variable for the next request" onclick={(e) => (e.stopPropagation(), onextract(pathTo(root, n.id) ?? '$', r.key))}>extract</button>
						{/if}
						{#if onassert && r.depth > 0}
							<button class="text-fg-subtle hover:text-fg" title="Check this value on every send" onclick={(e) => (e.stopPropagation(), onassert(pathTo(root, n.id) ?? '$', n))}>assert</button>
						{/if}
						{#if onuse && (n.kind === 'object' || n.kind === 'array')}
							<button class="text-accent hover:underline" onclick={(e) => (e.stopPropagation(), onuse(n))}>use as body</button>
						{/if}
					</span>
				{/if}
			</div>
		{/each}
	</div>
</div>

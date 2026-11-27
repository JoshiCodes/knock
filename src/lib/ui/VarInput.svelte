<script lang="ts">
	import { varsStore } from '$lib/state/vars.svelte';
	import { varTooltip } from '$lib/editor/cm';

	interface Props {
		value: string;
		placeholder?: string;
		class?: string;
		mono?: boolean;
		secret?: boolean;
		/** Visible field surface; for tables and forms where the field must stand out at rest. */
		boxed?: boolean;
		suggestions?: string[];
		oninput?: (v: string) => void;
		onkeydown?: (e: KeyboardEvent) => void;
		onblur?: () => void;
	}
	let {
		value = $bindable(''),
		placeholder = '',
		class: klass = '',
		mono = true,
		secret = false,
		boxed = false,
		suggestions = [],
		oninput,
		onkeydown,
		onblur
	}: Props = $props();

	let input: HTMLInputElement;
	let mirror: HTMLDivElement;
	let focused = $state(false);
	let reveal = $state(false);
	let menu = $state<{ items: { label: string; detail: string; insert: string }[]; index: number; from: number } | null>(null);
	let tip = $state<{ x: number; y: number; el: HTMLElement } | null>(null);

	type Part = { text: string; var?: string; missing?: boolean };
	let parts = $derived.by((): Part[] => {
		const out: Part[] = [];
		const re = /\{\{\s*([^{}]+?)\s*\}\}/g;
		let last = 0;
		let m: RegExpExecArray | null;
		const v = value ?? '';
		while ((m = re.exec(v))) {
			if (m.index > last) out.push({ text: v.slice(last, m.index) });
			const name = m[1];
			const missing =
				varsStore.ready && !name.startsWith('$') && !name.startsWith('secret.') && !name.startsWith('oauth.') && !varsStore.map.has(name);
			out.push({ text: m[0], var: name, missing });
			last = m.index + m[0].length;
		}
		if (last < v.length) out.push({ text: v.slice(last) });
		return out;
	});

	let masked = $derived(secret && !reveal && !focused && !!value && !/\{\{/.test(value));

	function syncScroll() {
		if (mirror && input) mirror.scrollLeft = input.scrollLeft;
	}

	function computeMenu() {
		const pos = input.selectionStart ?? 0;
		const before = value.slice(0, pos);
		const open = before.lastIndexOf('{{');
		if (open >= 0 && !before.slice(open).includes('}}')) {
			const q = before.slice(open + 2).trim().toLowerCase();
			const items = [
				...[...varsStore.map.values()].map((v) => ({ label: v.name, detail: v.scope ?? '', insert: v.name })),
				...varsStore.dynamic.map(([n, d]) => ({ label: n, detail: d, insert: n.replace('(...)', '()') }))
			]
				.filter((i) => i.label.toLowerCase().includes(q))
				.slice(0, 12);
			menu = items.length ? { items, index: 0, from: open + 2 } : null;
			return;
		}
		if (suggestions.length && document.activeElement === input) {
			const q = value.toLowerCase();
			const items = suggestions
				.filter((s) => s.toLowerCase().startsWith(q) && s.toLowerCase() !== q)
				.slice(0, 10)
				.map((s) => ({ label: s, detail: '', insert: s }));
			menu = items.length ? { items, index: 0, from: -1 } : null;
			return;
		}
		menu = null;
	}

	function pick(i: number) {
		if (!menu) return;
		const item = menu.items[i];
		if (menu.from < 0) {
			value = item.insert;
		} else {
			const pos = input.selectionStart ?? value.length;
			const after = value.slice(pos);
			const close = after.startsWith('}}') ? '' : '}}';
			value = value.slice(0, menu.from) + item.insert + close + after;
			const caret = menu.from + item.insert.length + 2;
			queueMicrotask(() => input.setSelectionRange(caret, caret));
		}
		menu = null;
		oninput?.(value);
	}

	function keydown(e: KeyboardEvent) {
		if (menu) {
			if (e.key === 'ArrowDown') {
				e.preventDefault();
				menu.index = (menu.index + 1) % menu.items.length;
				return;
			}
			if (e.key === 'ArrowUp') {
				e.preventDefault();
				menu.index = (menu.index - 1 + menu.items.length) % menu.items.length;
				return;
			}
			if (e.key === 'Enter' || e.key === 'Tab') {
				e.preventDefault();
				pick(menu.index);
				return;
			}
			if (e.key === 'Escape') {
				e.stopPropagation();
				menu = null;
				return;
			}
		}
		onkeydown?.(e);
	}

	function hover(e: MouseEvent) {
		// The input sits on top, so find the var under the pointer via the mirror.
		const spans = mirror?.querySelectorAll<HTMLElement>('[data-var]');
		if (!spans) return;
		for (const s of spans) {
			const r = s.getBoundingClientRect();
			if (e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom) {
				if (tip?.el.dataset.name !== s.dataset.var) {
					const el = varTooltip(s.dataset.var!);
					el.dataset.name = s.dataset.var!;
					tip = { x: r.left, y: r.top, el };
				}
				return;
			}
		}
		tip = null;
	}

	function mountTip(node: HTMLElement, el: HTMLElement) {
		node.append(el);
		return {
			update(next: HTMLElement) {
				node.replaceChildren(next);
			}
		};
	}
</script>

<div class="relative min-w-0 flex-1 {boxed ? 'rounded-sm border bg-input ' + (focused ? 'border-cyan-deep' : 'border-line hover:border-border-strong') : ''} {klass}">
	<div
		bind:this={mirror}
		aria-hidden="true"
		class="pointer-events-none absolute inset-0 overflow-hidden whitespace-pre px-[7px] py-[5px] text-[12.5px] leading-[18px] {mono ? 'mono' : ''}"
	>
		{#if masked}
			<span class="text-fg-muted">{'•'.repeat(Math.min(24, value.length))}</span>
		{:else}
			{#each parts as p}{#if p.var}<span data-var={p.var} class={p.missing ? 'cm-var-missing' : 'cm-var'}>{p.text}</span>{:else}<span class="text-fg">{p.text}</span>{/if}{/each}
		{/if}
	</div>
	<input
		bind:this={input}
		bind:value
		{placeholder}
		spellcheck="false"
		autocomplete="off"
		class="k-field relative !bg-transparent !text-transparent caret-[var(--k-text)] leading-[18px] {mono ? '' : '!font-sans'} {focused && !boxed ? '!bg-input' : ''} !border-transparent"
		style="-webkit-text-fill-color: transparent"
		oninput={() => {
			computeMenu();
			syncScroll();
			oninput?.(value);
		}}
		onscroll={syncScroll}
		onkeydown={keydown}
		onkeyup={syncScroll}
		onclick={syncScroll}
		onfocus={() => (focused = true)}
		onblur={() => {
			focused = false;
			setTimeout(() => (menu = null), 120);
			onblur?.();
		}}
		onmousemove={hover}
		onmouseleave={() => (tip = null)}
	/>
	{#if secret && value && !/\{\{/.test(value)}
		<button
			class="absolute right-1 top-1/2 -translate-y-1/2 px-1 text-[11px] text-fg-subtle hover:text-fg"
			onclick={() => (reveal = !reveal)}
			tabindex="-1">{reveal ? 'hide' : 'show'}</button
		>
	{/if}
	{#if menu}
		<div class="absolute left-0 top-full z-50 mt-1 max-h-64 min-w-[240px] overflow-auto rounded border border-line bg-input py-1 shadow-lg">
			{#each menu.items as item, i}
				<button
					class="flex w-full items-baseline gap-3 px-2.5 py-1 text-left {i === menu.index ? 'bg-accent-soft text-strong' : 'text-fg'} hover:bg-hover/40"
					onmousedown={(e) => {
						e.preventDefault();
						pick(i);
					}}
				>
					<span class="mono text-[12px]">{item.label}</span>
					<span class="truncate text-[11px] text-fg-subtle">{item.detail}</span>
				</button>
			{/each}
		</div>
	{/if}
	{#if tip}
		<div class="fixed z-50 rounded border border-line bg-input shadow-lg" style:left="{tip.x}px" style:top="{tip.y - 6}px" style:transform="translateY(-100%)" use:mountTip={tip.el}></div>
	{/if}
</div>

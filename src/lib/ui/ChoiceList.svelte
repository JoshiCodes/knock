<script lang="ts">
	// Full-width radio rows: a name and one line of what it means.
	let {
		value = $bindable(''),
		options,
		label,
		onchange
	}: { value?: string; options: { id: string; name: string; what: string }[]; label: string; onchange?: (v: string) => void } = $props();

	let list = $state<HTMLElement | null>(null);

	function choose(v: string) {
		if (v === value) return;
		value = v;
		onchange?.(v);
	}

	// One stop in the tab order; the arrows move and select, like any radio group.
	function onkeydown(e: KeyboardEvent) {
		const i = options.findIndex((o) => o.id === value);
		const next = { ArrowDown: i + 1, ArrowRight: i + 1, ArrowUp: i - 1, ArrowLeft: i - 1, Home: 0, End: options.length - 1 }[e.key];
		if (next === undefined) return;
		e.preventDefault();
		choose(options[(next + options.length) % options.length].id);
		list?.querySelector<HTMLElement>(`[data-choice="${CSS.escape(value)}"]`)?.focus();
	}
</script>

<div bind:this={list} role="radiogroup" aria-label={label} tabindex="-1" class="flex flex-col overflow-hidden rounded border border-line" {onkeydown}>
	{#each options as o, i (o.id)}
		{@const on = o.id === value}
		<button
			type="button"
			role="radio"
			aria-checked={on}
			data-choice={o.id}
			tabindex={on ? 0 : -1}
			class="grid grid-cols-[10rem_1fr] items-baseline gap-3 px-3 py-2.5 text-left outline-none focus-visible:outline focus-visible:outline-1 focus-visible:-outline-offset-1 focus-visible:outline-cyan-deep {i ? 'border-t border-line' : ''} {on ? 'bg-hover shadow-[inset_2px_0_0_var(--knock-cyan)]' : 'hover:bg-hover/50'}"
			onclick={() => choose(o.id)}
		>
			<span class="font-bold {on ? 'text-strong' : 'text-fg'}">{o.name}</span>
			<span class="text-[12px] {on ? 'text-soft' : 'text-fg-muted'}">{o.what}</span>
		</button>
	{/each}
</div>

<script lang="ts">
	import Icon from '$lib/ui/Icon.svelte';
	import type { Tab } from '$lib/state/workspace.svelte';
	import type { AssertRule, AssertTarget, ExtractRule, Json } from '$lib/types';

	let { tab }: { tab: Tab } = $props();
	let req = $derived(tab.draft!);

	const TARGETS: AssertTarget[] = ['status', 'header', 'json', 'time', 'size', 'body'];
	const OPS = ['equals', 'not_equals', 'contains', 'exists', 'type', 'matches', 'gt', 'lt'] as const;
	type Op = (typeof OPS)[number];
	const OP_LABEL: Record<Op, string> = {
		equals: 'equals',
		not_equals: 'not equals',
		contains: 'contains',
		exists: 'exists',
		type: 'is type',
		matches: 'matches regex',
		gt: '>',
		lt: '<'
	};

	function opOf(r: AssertRule): Op {
		return OPS.find((o) => r[o] !== undefined) ?? 'equals';
	}

	function valueText(r: AssertRule): string {
		const v = r[opOf(r)];
		if (v === undefined) return '';
		return typeof v === 'string' ? v : JSON.stringify(v);
	}

	function parseValue(op: Op, text: string): Json {
		if (op === 'exists') return text.trim() !== 'false';
		if (op === 'gt' || op === 'lt') return Number(text) || 0;
		if (op === 'matches' || op === 'type') return text;
		try {
			return JSON.parse(text);
		} catch {
			return text;
		}
	}

	function setOp(r: AssertRule, op: Op) {
		const text = valueText(r);
		for (const o of OPS) delete r[o];
		(r as unknown as Record<string, unknown>)[op] = parseValue(op, op === 'exists' ? 'true' : text);
	}

	function setValue(r: AssertRule, text: string) {
		const op = opOf(r);
		(r as unknown as Record<string, unknown>)[op] = parseValue(op, text);
	}

	let results = $derived(tab.result?.result.output.asserts ?? []);
	let extracted = $derived(tab.result?.result.output.extracted ?? []);
	const resultFor = (i: number) => results.filter((a) => a.index === i && !a.script);
	const needsPath = (t: AssertTarget) => t === 'header' || t === 'json';

	function addAssert() {
		req.assert!.push({ on: 'status', equals: 200 });
	}
	function addExtract() {
		req.extract!.push({ var: '', from: 'json', path: '$.' } as ExtractRule);
	}
</script>

<div class="p-3">
	<div class="mb-1.5 flex items-center">
		<span class="k-label flex-1">Assertions</span>
		<button class="text-[12px] text-accent hover:underline" onclick={addAssert}>Add assertion</button>
	</div>
	{#if !req.assert!.length}
		<p class="py-2 text-[12px] text-fg-subtle">Check status, headers, JSON values or timing after every send. Results show in the response.</p>
	{/if}
	{#each req.assert! as r, i (i)}
		{@const res = resultFor(i)}
		{@const passed = res.length ? res.every((x) => x.passed) : null}
		<div class="group flex items-center gap-1.5 border-b border-line/60 py-1 text-[12.5px] {r.enabled === false ? 'opacity-55' : ''}">
			<input type="checkbox" class="mx-1 size-3.5 accent-[var(--knock-cyan)]" checked={r.enabled !== false} onchange={(e) => (r.enabled = (e.currentTarget as HTMLInputElement).checked ? undefined : false)} />
			<select class="k-field !w-[84px]" bind:value={r.on}>
				{#each TARGETS as t}<option value={t}>{t}</option>{/each}
			</select>
			{#if needsPath(r.on)}
				<input class="k-field mono !w-[30%]" placeholder={r.on === 'json' ? '$.data.id' : 'Content-Type'} bind:value={() => r.path ?? '', (v) => (r.path = v || undefined)} />
			{/if}
			<select class="k-field !w-[118px]" value={opOf(r)} onchange={(e) => setOp(r, (e.currentTarget as HTMLSelectElement).value as Op)}>
				{#each OPS as o}<option value={o}>{OP_LABEL[o]}</option>{/each}
			</select>
			{#if opOf(r) === 'exists'}
				<select class="k-field !w-[80px]" value={String(r.exists)} onchange={(e) => (r.exists = (e.currentTarget as HTMLSelectElement).value === 'true')}>
					<option value="true">yes</option>
					<option value="false">no</option>
				</select>
			{:else if opOf(r) === 'type'}
				<select class="k-field !w-[110px]" value={r.type} onchange={(e) => (r.type = (e.currentTarget as HTMLSelectElement).value)}>
					{#each ['string', 'number', 'integer', 'boolean', 'object', 'array', 'null'] as t}<option value={t}>{t}</option>{/each}
				</select>
			{:else}
				<input class="k-field mono flex-1" value={valueText(r)} oninput={(e) => setValue(r, (e.currentTarget as HTMLInputElement).value)} />
			{/if}
			<span class="w-12 shrink-0 text-right text-[11.5px] {passed === null ? 'text-fg-subtle' : passed ? 'text-ok' : 'text-delete'}" title={res.map((x) => `expected ${x.expected}, got ${x.actual}`).join('\n')}>
				{passed === null ? '' : passed ? 'pass' : 'fail'}
			</span>
			<button class="grid size-6 place-items-center text-fg-subtle opacity-0 hover:text-delete group-hover:opacity-100" onclick={() => req.assert!.splice(i, 1)} title="Remove"><Icon name="x" size={12} /></button>
		</div>
	{/each}

	<div class="mb-1.5 mt-6 flex items-center">
		<span class="k-label flex-1">Extract into variables</span>
		<button class="text-[12px] text-accent hover:underline" onclick={addExtract}>Add rule</button>
	</div>
	{#if !req.extract!.length}
		<p class="py-2 text-[12px] text-fg-subtle">Take a value from the response (a token, an id) and store it as a runtime variable for the next request.</p>
	{/if}
	{#each req.extract! as r, i (i)}
		{@const got = extracted.find((x) => x.var === r.var)}
		<div class="group flex items-center gap-1.5 border-b border-line/60 py-1 text-[12.5px] {r.enabled === false ? 'opacity-55' : ''}">
			<input type="checkbox" class="mx-1 size-3.5 accent-[var(--knock-cyan)]" checked={r.enabled !== false} onchange={(e) => (r.enabled = (e.currentTarget as HTMLInputElement).checked ? undefined : false)} />
			<input class="k-field mono !w-[22%]" placeholder="variable" bind:value={r.var} />
			<span class="text-fg-subtle">from</span>
			<select class="k-field !w-[84px]" bind:value={r.from}>
				{#each ['json', 'header', 'cookie', 'regex', 'status'] as f}<option value={f}>{f}</option>{/each}
			</select>
			{#if r.from !== 'status'}
				<input class="k-field mono flex-1" placeholder={r.from === 'json' ? '$.token' : r.from === 'regex' ? 'id=(\\w+)' : 'name'} bind:value={r.path} />
			{:else}
				<span class="flex-1"></span>
			{/if}
			<label class="flex items-center gap-1 text-[11.5px] text-fg-muted" title="Keep after restart">
				<input type="checkbox" class="size-3 accent-[var(--knock-cyan)]" checked={!!r.persist} onchange={(e) => (r.persist = (e.currentTarget as HTMLInputElement).checked || undefined)} />keep
			</label>
			<span class="mono w-28 shrink-0 truncate text-right text-[11.5px] {got?.error ? 'text-delete' : 'text-fg-muted'}" title={got?.error ?? got?.value ?? ''}>{got ? (got.error ? 'error' : (got.value ?? 'no match')) : ''}</span>
			<button class="grid size-6 place-items-center text-fg-subtle opacity-0 hover:text-delete group-hover:opacity-100" onclick={() => req.extract!.splice(i, 1)} title="Remove"><Icon name="x" size={12} /></button>
		</div>
	{/each}
</div>

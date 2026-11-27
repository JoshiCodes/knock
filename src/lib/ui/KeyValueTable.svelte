<script lang="ts">
	import type { KeyValue } from '$lib/types';
	import VarInput from './VarInput.svelte';
	import Icon from './Icon.svelte';

	interface Props {
		rows: KeyValue[];
		namePlaceholder?: string;
		valuePlaceholder?: string;
		nameSuggestions?: string[];
		valueSuggestions?: (name: string) => string[];
		separator?: string;
		bulk?: boolean;
		readonlyNames?: boolean;
		onchange?: () => void;
	}
	let {
		rows = $bindable(),
		namePlaceholder = 'Name',
		valuePlaceholder = 'Value',
		nameSuggestions = [],
		valueSuggestions,
		separator = ':',
		bulk = $bindable(false),
		readonlyNames = false,
		onchange
	}: Props = $props();

	/** Writing into the trailing empty row turns it into a real row in place, so focus stays put. */
	function set(i: number, field: 'name' | 'value', v: string) {
		if (i >= rows.length) rows.push({ name: '', value: '', [field]: v });
		else rows[i][field] = v;
		onchange?.();
	}

	function toText(rs: KeyValue[]) {
		return rs.map((r) => `${r.enabled === false ? '// ' : ''}${r.name}${separator} ${r.value}`).join('\n');
	}
	let bulkText = $state('');
	$effect(() => {
		if (bulk) bulkText = toText(rows);
	});

	function fromText(text: string) {
		const out: KeyValue[] = [];
		for (const raw of text.split('\n')) {
			if (!raw.trim()) continue;
			let line = raw;
			let enabled = true;
			if (line.trimStart().startsWith('//')) {
				enabled = false;
				line = line.trimStart().slice(2).trimStart();
			}
			const i = line.indexOf(separator);
			const name = (i < 0 ? line : line.slice(0, i)).trim();
			const value = i < 0 ? '' : line.slice(i + separator.length).trim();
			const prev = rows.find((r) => r.name === name);
			out.push({ ...(prev ?? {}), name, value, ...(enabled ? { enabled: undefined } : { enabled: false }) });
		}
		rows = out;
		onchange?.();
	}

	function remove(i: number) {
		rows.splice(i, 1);
		onchange?.();
	}
</script>

{#if bulk}
	<textarea
		class="k-field mono h-full min-h-[160px] w-full resize-none !border-line !bg-input p-2 leading-relaxed"
		bind:value={bulkText}
		spellcheck="false"
		oninput={() => fromText(bulkText)}
		placeholder="Name{separator} value, one per line. Prefix with // to disable."
	></textarea>
{:else}
	<div class="flex flex-col text-[12.5px]">
		{#each readonlyNames ? rows : [...rows, null] as row, i (i)}
			{@const real = row !== null}
			<div class="group flex items-center gap-1 border-b border-line/60 py-0.5 {row?.enabled === false ? 'opacity-55' : ''}">
				{#if real}
					<input
						type="checkbox"
						class="mx-1.5 size-3.5 accent-[var(--knock-cyan)]"
						checked={row.enabled !== false}
						title={row.enabled === false ? 'Disabled' : 'Enabled'}
						onchange={(e) => {
							rows[i].enabled = (e.currentTarget as HTMLInputElement).checked ? undefined : false;
							onchange?.();
						}}
					/>
				{:else}
					<span class="mx-1.5 size-3.5 shrink-0"></span>
				{/if}
				<div class="flex w-[38%] min-w-0">
					{#if readonlyNames}
						<span class="mono truncate px-[7px] py-[5px] text-soft">{row?.name}</span>
					{:else}
						<VarInput value={row?.name ?? ''} placeholder={namePlaceholder} suggestions={nameSuggestions} oninput={(v) => set(i, 'name', v)} />
					{/if}
				</div>
				<div class="flex min-w-0 flex-1">
					<VarInput value={row?.value ?? ''} placeholder={valuePlaceholder} suggestions={valueSuggestions?.(row?.name ?? '') ?? []} oninput={(v) => set(i, 'value', v)} />
				</div>
				{#if real}
					<button class="grid size-6 place-items-center rounded text-fg-subtle opacity-0 hover:text-delete group-hover:opacity-100" title="Remove" onclick={() => remove(i)}>
						<Icon name="x" size={12} />
					</button>
				{:else}
					<span class="size-6 shrink-0"></span>
				{/if}
			</div>
		{/each}
	</div>
{/if}

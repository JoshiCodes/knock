<script lang="ts">
	import { onMount } from 'svelte';
	import { invoke } from '@tauri-apps/api/core';
	import { listen } from '@tauri-apps/api/event';
	import { save as saveDialog } from '@tauri-apps/plugin-dialog';
	import { Modal, Button, Switch, NumberInput, Progress, toast } from '@joshicodes/cock';
	import Icon from '$lib/ui/Icon.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { errorText } from '$lib/api';
	import { formatMs, methodColor, statusColor } from '$lib/request';
	import type { AssertResult } from '$lib/types';

	let { col, folder }: { col: string; folder: string } = $props();

	interface Item {
		id: string;
		name: string;
		method: string;
		url: string;
		status: number | null;
		ms: number;
		passed: boolean;
		skipped: boolean;
		asserts: AssertResult[];
		error: string | null;
	}

	let collection = $derived(ws.collection(col));
	let env = $state<string | null>(ws.env(col));
	let bail = $state(false);
	let delay = $state(0);
	let running = $state(false);
	let items = $state<Item[]>([]);
	let total = $state(0);
	let result = $state<{ report: { passed: number; failed: number; skipped: number; total_ms: number }; json: string; junit: string } | null>(null);
	let open = $state(true);
	let expanded = $state<string | null>(null);

	onMount(() => {
		const un = listen<[number, number, Item]>('run-progress', (e) => {
			const [, t, item] = e.payload;
			total = t;
			items.push(item);
		});
		return () => {
			un.then((f) => f());
		};
	});

	async function start() {
		running = true;
		items = [];
		result = null;
		try {
			result = await invoke('runner_run', { col, folder, env, bail, delayMs: delay });
		} catch (e) {
			toast.error('Run failed', { description: errorText(e) });
		} finally {
			running = false;
		}
	}

	async function exportAs(kind: 'json' | 'junit') {
		if (!result) return;
		const path = await saveDialog({ defaultPath: kind === 'json' ? 'knock-run.json' : 'knock-run.xml' });
		if (!path) return;
		await invoke('write_text_file', { path, text: kind === 'json' ? result.json : result.junit });
		toast.success('Report saved');
	}

	function close() {
		open = false;
		dialogs.current = null;
	}

	let title = $derived(folder ? `Run ${folder}` : `Run ${collection?.name ?? 'collection'}`);
</script>

<Modal bind:open {title} size="xl" onclose={close}>
	<div class="flex flex-col gap-4">
		<div class="flex flex-wrap items-center gap-5">
			<label class="flex items-center gap-2">
				<span class="text-fg-muted">Environment</span>
				<select class="k-field !w-44 !border-line !bg-input !font-sans" bind:value={env} disabled={running}>
					<option value={null}>None</option>
					{#each collection?.environments ?? [] as e}<option value={e.id}>{e.name}</option>{/each}
				</select>
			</label>
			<Switch bind:checked={bail} disabled={running}>Stop at first failure</Switch>
			<label class="flex items-center gap-2">
				<span class="text-fg-muted">Delay</span>
				<NumberInput size="sm" class="w-28" unit="ms" min={0} step={100} bind:value={() => delay, (v) => (delay = v ?? 0)} />
			</label>
		</div>

		{#if running || items.length}
			<Progress value={total ? (items.length / total) * 100 : undefined} size="sm" />
		{/if}

		<div class="max-h-[50vh] min-h-24 overflow-auto rounded border border-line text-[12.5px]">
			{#each items as it (it.id)}
				<button class="flex w-full items-center gap-3 border-b border-line/60 px-3 py-1.5 text-left hover:bg-hover/40" onclick={() => (expanded = expanded === it.id ? null : it.id)}>
					<Icon name={it.skipped ? 'minus' : it.passed ? 'check' : 'x'} size={13} class={it.skipped ? 'text-fg-subtle' : it.passed ? 'text-ok' : 'text-delete'} />
					<span class="mono w-14 text-[11px] font-bold {methodColor(it.method)}">{it.method}</span>
					<span class="mono w-9 {statusColor(it.status)}">{it.status ?? (it.skipped ? '' : 'ERR')}</span>
					<span class="min-w-0 flex-1 truncate">{it.name}</span>
					{#if it.asserts.length}<span class="text-[11px] {it.asserts.every((a) => a.passed) ? 'text-ok' : 'text-delete'}">{it.asserts.filter((a) => a.passed).length}/{it.asserts.length}</span>{/if}
					<span class="mono w-16 text-right text-[11px] text-fg-subtle">{formatMs(it.ms)}</span>
				</button>
				{#if expanded === it.id}
					<div class="selectable border-b border-line/60 bg-input px-10 py-2 text-[12px]">
						<div class="mono break-all text-fg-muted">{it.url}</div>
						{#if it.error}<div class="mt-1 text-delete">{it.error}</div>{/if}
						{#each it.asserts as a}
							<div class="mt-1 flex gap-2"><span class={a.passed ? 'text-ok' : 'text-delete'}>{a.passed ? 'pass' : 'fail'}</span><span>{a.label}</span>{#if !a.passed}<span class="text-fg-muted">{a.script ? a.actual : `expected ${a.expected}, got ${a.actual}`}</span>{/if}</div>
						{/each}
						<button class="mt-2 text-accent hover:underline" onclick={() => (ws.openRequest(col, it.id, false), close())}>Open request</button>
					</div>
				{/if}
			{:else}
				<p class="p-4 text-fg-subtle">{running ? 'Starting…' : 'Requests run one after another in sidebar order. Extracted values carry over to the next request.'}</p>
			{/each}
		</div>

		{#if result}
			<p class="text-fg">
				<span class="text-ok">{result.report.passed} passed</span>,
				<span class={result.report.failed ? 'text-delete' : 'text-fg-muted'}>{result.report.failed} failed</span>,
				<span class="text-fg-muted">{result.report.skipped} skipped</span>
				<span class="text-fg-subtle">in {formatMs(result.report.total_ms)}</span>
			</p>
		{/if}
	</div>
	{#snippet footer()}
		<div class="flex w-full items-center gap-2">
			{#if result}
				<Button variant="ghost" onclick={() => exportAs('json')}>Export JSON</Button>
				<Button variant="ghost" onclick={() => exportAs('junit')}>Export JUnit</Button>
			{/if}
			<span class="flex-1"></span>
			<Button variant="ghost" onclick={close}>Close</Button>
			<Button onclick={start} loading={running}>{items.length ? 'Run again' : 'Run'}</Button>
		</div>
	{/snippet}
</Modal>

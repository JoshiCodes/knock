<script lang="ts">
	import { ThemeToggle, Switch, NumberInput, toast } from '@joshicodes/cock';
	import KeyValueTable from '$lib/ui/KeyValueTable.svelte';
	import { api, errorText } from '$lib/api';
	import { ws } from '$lib/state/workspace.svelte';
	import type { KeyValue } from '$lib/types';
	import Mark from '$lib/ui/Mark.svelte';
	import { updates } from '$lib/state/updates.svelte';
	import { look, type Style, type Tube } from '$lib/state/look.svelte';

	let checkResult = $state('');
	async function checkNow() {
		checkResult = '';
		const r = await updates.check(true);
		if (r) checkResult = r.newer ? `knock ${r.version} is available.` : `You have the latest version (${r.version || version}).`;
	}

	let globals = $state<KeyValue[]>([]);
	let version = $state('');
	let historyMb = $state(Number(localStorage.getItem('knock.historyBodyLimit') ?? 1024 * 1024) / 1024 / 1024);
	let fontScale = $state(Number(localStorage.getItem('knock.fontScale') ?? 100));

	$effect(() => {
		api.globalsGet().then((g) => (globals = Object.entries(g).map(([name, value]) => ({ name, value }))));
		api.version().then((v) => (version = v));
	});

	async function saveGlobals() {
		try {
			await api.globalsSave(Object.fromEntries(globals.filter((g) => g.name).map((g) => [g.name, g.value])));
		} catch (e) {
			toast.error('Could not save globals', { description: errorText(e) });
		}
	}

	$effect(() => {
		localStorage.setItem('knock.historyBodyLimit', String(Math.round(historyMb * 1024 * 1024)));
	});
	$effect(() => {
		localStorage.setItem('knock.fontScale', String(fontScale));
		document.body.style.zoom = `${fontScale / 100}`;
	});
</script>

<div class="k-scroll h-full">
	<div class="mx-auto flex max-w-2xl flex-col gap-8 px-6 py-6">
		<h1 class="text-[20px] font-bold text-strong">Settings</h1>

		<section class="flex flex-col gap-4">
			<h2 class="k-label">Appearance</h2>
			<div class="flex items-center gap-4">
				<div class="flex-1">
					<div>Style</div>
					<div class="text-[12px] text-fg-subtle">Phosphor turns knock into a monochrome terminal screen, in green or amber.</div>
				</div>
				<select class="k-field !w-40 !border-line !bg-input !font-sans" value={look.style} onchange={(e) => look.setStyle((e.currentTarget as HTMLSelectElement).value as Style)}>
					<option value="standard">Standard</option>
					<option value="green">Phosphor green</option>
					<option value="amber">Phosphor amber</option>
				</select>
			</div>
			{#if look.phosphor}
				<div class="flex items-center gap-4">
					<div class="flex-1">
						<div>Tube effect</div>
						<div class="text-[12px] text-fg-subtle">Soft adds faint scanlines. Full adds glow, a darker edge and a slow rolling band.</div>
					</div>
					<select class="k-field !w-40 !border-line !bg-input !font-sans" value={look.tube} onchange={(e) => look.setTube((e.currentTarget as HTMLSelectElement).value as Tube)}>
						<option value="off">Off</option>
						<option value="soft">Soft</option>
						<option value="full">Full</option>
					</select>
				</div>
			{:else}
				<div class="flex items-center gap-4">
					<span class="flex-1">Theme</span>
					<ThemeToggle variant="segmented" />
				</div>
			{/if}
			<div class="flex items-center gap-4">
				<span class="flex-1">Response position</span>
				<select class="k-field !w-40 !border-line !bg-input !font-sans" value={ws.layout} onchange={(e) => ws.setLayout((e.currentTarget as HTMLSelectElement).value as 'columns' | 'rows')}>
					<option value="columns">Beside the request</option>
					<option value="rows">Below the request</option>
				</select>
			</div>
			<div class="flex items-center gap-4">
				<span class="flex-1">Interface size</span>
				<NumberInput size="sm" class="w-28" unit="%" min={80} max={160} step={5} bind:value={() => fontScale, (v) => (fontScale = v ?? 100)} />
			</div>
		</section>

		<section class="flex flex-col gap-4">
			<h2 class="k-label">Privacy</h2>
			<div class="flex items-center gap-4">
				<div class="flex-1">
					<div>Mask secrets</div>
					<div class="text-[12px] text-fg-subtle">Tokens and secret values show as dots in the auth debugger and previews. Exports are always masked.</div>
				</div>
				<Switch checked={ws.maskSecrets} onchange={(v) => ws.setMask(v)} aria-label="Mask secrets" />
			</div>
			<div class="flex items-center gap-4">
				<div class="flex-1">
					<div>Keep response bodies in history</div>
					<div class="text-[12px] text-fg-subtle">Bodies up to this size are stored; 500 MB in total, oldest dropped first. 0 keeps none.</div>
				</div>
				<NumberInput size="sm" class="w-28" unit="MB" min={0} max={50} step={1} bind:value={() => historyMb, (v) => (historyMb = v ?? 0)} />
			</div>
		</section>

		<section class="flex flex-col gap-4">
			<h2 class="k-label">Updates</h2>
			<div class="flex items-center gap-4">
				<div class="flex-1">
					<div>Tell me about new versions</div>
					<div class="text-[12px] text-fg-subtle">Once a day knock asks GitHub for the latest release. Nothing else is sent. On macOS and Windows knock can install signed updates when you confirm; on Linux, update through your package manager.</div>
				</div>
				<Switch checked={updates.mode === 'on'} onchange={(v) => updates.choose(v)} aria-label="Check for updates" />
			</div>
			<div class="flex items-center gap-3 text-[12px]">
				<button class="rounded-sm border border-line px-3 py-1 hover:border-border-strong disabled:opacity-40" disabled={updates.checking} onclick={checkNow}>
					{updates.checking ? 'Checking…' : 'Check now'}
				</button>
				{#if checkResult}<span class="text-fg-muted">{checkResult}</span>{/if}
				{#if updates.lastError}<span class="text-delete">{updates.lastError}</span>{/if}
			</div>
		</section>

		<section>
			<h2 class="k-label mb-2">Global variables</h2>
			<p class="mb-2 text-[12px] text-fg-subtle">Available in every collection, stored on this machine only. Anything defined in a collection wins.</p>
			<KeyValueTable bind:rows={globals} onchange={saveGlobals} />
		</section>

		<section class="flex items-center gap-3 border-t border-line pt-6 text-fg-muted">
			<Mark size={20} class="text-cyan [:root:not(.dark)_&]:text-cyan-deep" />
			<span>knock {version}</span>
			<span class="text-fg-subtle">MIT licensed. No telemetry, no account; update checks only if you turn them on.</span>
		</section>
	</div>
</div>

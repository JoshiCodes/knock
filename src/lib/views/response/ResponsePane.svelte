<script lang="ts">
	import { save as saveDialog } from '@tauri-apps/plugin-dialog';
	import { toast } from '@joshicodes/cock';
	import Icon from '$lib/ui/Icon.svelte';
	import Mark from '$lib/ui/Mark.svelte';
	import Knocking from '$lib/ui/Knocking.svelte';
	import { look } from '$lib/state/look.svelte';
	import { api, errorText } from '$lib/api';
	import { ws, type Tab } from '$lib/state/workspace.svelte';
	import { formatBytes, formatMs, statusColor } from '$lib/request';
	import { loadBody } from '$lib/response';
	import { statusHint } from '$lib/status';
	import BodyView from './BodyView.svelte';
	import HeadersView from './HeadersView.svelte';
	import TimelineView from './TimelineView.svelte';
	import TestsView from './TestsView.svelte';
	import AuthDebugView from '$lib/views/auth/AuthDebugView.svelte';

	let { tab }: { tab: Tab } = $props();
	let out = $derived(tab.result?.result.output);
	let resp = $derived(out?.response ?? null);

	type Section = 'body' | 'headers' | 'cookies' | 'timeline' | 'tests' | 'auth';
	let section = $state<Section>('body');

	$effect(() => {
		if (tab.result) loadBody(tab);
	});

	// A failing auth flow opens the debugger by itself.
	$effect(() => {
		const o = out;
		if (!o) return;
		const authFailed = o.auth.steps.some((s) => s.status === 'error');
		if (authFailed) section = 'auth';
		else if (o.error?.startsWith('pre-request script') && o.logs?.length) section = 'tests';
	});

	let assertsPassed = $derived(out?.asserts.filter((a) => a.passed).length ?? 0);
	let assertsTotal = $derived(out?.asserts.length ?? 0);
	let authHint = $derived(resp && (resp.status === 401 || resp.status === 403) && out?.auth);

	async function copyBody() {
		await loadBody(tab);
		const text = tab.result?.bodyText ?? '';
		await navigator.clipboard.writeText(text);
		toast.success('Body copied');
	}

	async function saveBody() {
		const id = tab.result?.result.body_id;
		if (!id) return;
		const path = await saveDialog({ title: 'Save response body' });
		if (!path) return;
		try {
			await api.responseSave(id, path);
			toast.success('Saved');
		} catch (e) {
			toast.error('Could not save', { description: errorText(e) });
		}
	}
</script>

<div class="flex h-full min-h-0 flex-col bg-panel">
	{#if tab.sending}
		<div class="flex h-full flex-col items-center justify-center gap-3 text-fg-muted">
			{#if look.phosphor}
				<Knocking size={96} class="text-strong" />
				<span class="mono text-[13px] tracking-[0.12em] text-strong">KNOCKING…</span>
			{:else}
				<Mark size={40} class="animate-[spin_2.4s_linear_infinite] text-cyan [:root:not(.dark)_&]:text-cyan-deep" />
				<span>Knocking…</span>
			{/if}
		</div>
	{:else if tab.error}
		<div class="flex flex-col gap-2 p-5">
			<div class="flex items-center gap-2 text-delete"><Icon name="alert" /> <span class="font-bold">Request failed</span></div>
			<pre class="mono selectable whitespace-pre-wrap break-words text-[12.5px] text-fg">{tab.error}</pre>
		</div>
	{:else if !out}
		<div class="flex h-full flex-col items-center justify-center gap-4 text-fg-subtle">
			<Mark size={72} class="text-line" />
			<p>Nobody has knocked yet. <span class="text-fg-muted">Ctrl+Enter</span> sends the request.</p>
		</div>
	{:else}
		<div class="flex h-11 shrink-0 items-center gap-4 border-b border-line px-3">
			{#if resp}
				<span class="flex cursor-help items-baseline gap-2" title={statusHint(resp.status)}>
					<span class="mono text-[15px] font-bold {statusColor(resp.status)}" class:k-status-err={resp.status >= 400}>{resp.status}</span>
					<span class="text-fg-muted">{resp.status_text}</span>
				</span>
				<span class="mono text-[12px] text-fg-muted" title="Total time">{formatMs(resp.timings.total_ms)}</span>
				<span class="mono text-[12px] text-fg-muted" title="Body size">{formatBytes(resp.size)}</span>
				<span class="mono text-[12px] text-fg-subtle">HTTP/{resp.http_version}</span>
				{#if assertsTotal}
					<button class="mono text-[12px] {assertsPassed === assertsTotal ? 'text-ok' : 'text-delete'} hover:underline" onclick={() => (section = 'tests')}>
						{assertsPassed}/{assertsTotal} tests
					</button>
				{/if}
				{#if out.retried}<span class="text-[12px] text-post" title="The token was refreshed after a 401 and the request sent again">retried</span>{/if}
			{:else if out.error}
				<span class="flex items-center gap-2 text-delete"><Icon name="alert" />{out.error}</span>
			{/if}
			<span class="flex-1"></span>
			{#if resp}
				<button class="grid size-7 place-items-center rounded text-fg-muted hover:bg-hover hover:text-fg" title="Copy body" onclick={copyBody}><Icon name="copy" /></button>
				<button class="grid size-7 place-items-center rounded text-fg-muted hover:bg-hover hover:text-fg" title="Save body to file" onclick={saveBody}><Icon name="download" /></button>
			{/if}
		</div>

		{#if authHint}
			<div class="flex shrink-0 items-start gap-2 border-b border-l-2 border-b-line border-l-delete bg-delete/8 px-3 py-2 text-[12px]">
				<Icon name="lock" size={13} class="mt-0.5 text-delete" />
				<div class="min-w-0 flex-1">
					{#if out.auth.kind === 'none' || !out.auth.kind}
						<span class="text-fg">No auth was sent.</span>
						<span class="text-fg-muted">The request inherits "none". Set auth on the request, folder or collection.</span>
					{:else}
						<span class="text-fg">Sent {out.auth.kind} auth from the {out.auth.origin}{out.auth.origin !== 'request' ? ` (${out.auth.source})` : ''}:</span>
						{#each out.auth.sent as s}
							<span class="mono ml-1 text-fg-muted">{s.name}: {ws.maskSecrets ? '••••••' : s.value.length > 60 ? s.value.slice(0, 60) + '…' : s.value}</span>
						{/each}
					{/if}
				</div>
				<button class="shrink-0 text-accent hover:underline" onclick={() => (section = 'auth')}>Open auth debugger</button>
			</div>
		{/if}

		<nav class="flex h-9 shrink-0 items-stretch gap-0.5 border-b border-line px-2">
			{#each [['body', 'Body'], ['headers', `Headers`], ['cookies', 'Cookies'], ['timeline', 'Timeline'], ['tests', 'Tests'], ['auth', 'Auth']] as [id, label]}
				<button class="relative flex items-center gap-1.5 px-2.5 {section === id ? 'text-strong' : 'text-fg-muted hover:text-fg'}" onclick={() => (section = id as Section)}>
					{label}
					{#if id === 'headers' && resp}<span class="mono text-[10.5px] text-fg-subtle">{resp.headers.length}</span>{/if}
					{#if id === 'cookies' && resp?.cookies.length}<span class="mono text-[10.5px] text-fg-subtle">{resp.cookies.length}</span>{/if}
					{#if id === 'tests' && assertsTotal}<span class="mono text-[10.5px] {assertsPassed === assertsTotal ? 'text-ok' : 'text-delete'}">{assertsPassed}/{assertsTotal}</span>{/if}
					{#if id === 'auth' && out.auth.steps.some((s) => s.status === 'error')}<span class="text-[10.5px] text-delete">failed</span>{/if}
					{#if section === id}<span class="absolute inset-x-2 bottom-0 h-0.5 bg-cyan"></span>{/if}
				</button>
			{/each}
		</nav>

		<div class="min-h-0 flex-1">
			{#if section === 'body'}
				{#if resp}<BodyView {tab} />{:else}<p class="p-4 text-fg-muted">No response.</p>{/if}
			{:else if section === 'headers'}
				<HeadersView {tab} />
			{:else if section === 'cookies'}
				<HeadersView {tab} cookies />
			{:else if section === 'timeline'}
				<TimelineView {tab} />
			{:else if section === 'tests'}
				<TestsView {tab} />
			{:else if section === 'auth'}
				<AuthDebugView debug={out.auth} {tab} />
			{/if}
		</div>
	{/if}
</div>

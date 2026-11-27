<script lang="ts">
	import type { Tab } from '$lib/state/workspace.svelte';
	import { formatBytes, formatMs, statusColor } from '$lib/request';

	let { tab }: { tab: Tab } = $props();
	let resp = $derived(tab.result!.result.output.response);
	let t = $derived(resp?.timings);

	let phases = $derived.by(() => {
		if (!t) return [];
		const out: { label: string; ms: number; start: number; cls: string }[] = [];
		let at = 0;
		if (t.redirect_ms > 0) {
			out.push({ label: 'Redirects', ms: t.redirect_ms, start: at, cls: 'bg-post' });
			at += t.redirect_ms;
		}
		const wait = Math.max(0, t.ttfb_ms - t.redirect_ms);
		out.push({ label: 'Connect and wait for first byte', ms: wait, start: at, cls: 'bg-get' });
		at += wait;
		out.push({ label: 'Download', ms: t.download_ms, start: at, cls: 'bg-ok' });
		return out;
	});
	let total = $derived(Math.max(t?.total_ms ?? 1, 1));
</script>

{#if resp && t}
	<div class="k-scroll selectable h-full p-4 text-[12.5px]">
		<div class="mb-5 flex flex-col gap-2">
			{#each phases as p}
				<div class="flex items-center gap-3">
					<span class="w-56 shrink-0 text-fg-muted">{p.label}</span>
					<div class="relative h-3 flex-1 rounded-sm bg-hover/60">
						<div class="absolute top-0 h-3 rounded-sm {p.cls}" style:left="{(p.start / total) * 100}%" style:width="{Math.max(0.5, (p.ms / total) * 100)}%"></div>
					</div>
					<span class="mono w-20 shrink-0 text-right text-fg">{formatMs(p.ms)}</span>
				</div>
			{/each}
			<div class="flex items-center gap-3 border-t border-line pt-2">
				<span class="w-56 shrink-0 font-bold text-fg">Total</span>
				<span class="flex-1"></span>
				<span class="mono w-20 shrink-0 text-right font-bold text-strong">{formatMs(t.total_ms)}</span>
			</div>
		</div>

		<div class="grid grid-cols-[180px_1fr] gap-y-1.5">
			<span class="text-fg-muted">Final URL</span><span class="mono break-all">{resp.url}</span>
			<span class="text-fg-muted">HTTP version</span><span class="mono">HTTP/{resp.http_version}</span>
			<span class="text-fg-muted">Remote address</span><span class="mono">{resp.remote_addr ?? 'unknown'}</span>
			<span class="text-fg-muted">Headers</span><span class="mono">{formatBytes(resp.header_size)}</span>
			<span class="text-fg-muted">Body</span><span class="mono">{formatBytes(resp.size)}</span>
		</div>

		{#if resp.redirects.length}
			<div class="k-label mb-2 mt-6">Redirect chain</div>
			{#each resp.redirects as h, i}
				<div class="mono flex items-baseline gap-3 border-b border-line/50 py-1.5">
					<span class="w-5 text-fg-subtle">{i + 1}</span>
					<span class="font-bold">{h.method}</span>
					<span class="{statusColor(h.status)} w-9">{h.status}</span>
					<span class="min-w-0 flex-1 break-all">{h.url}</span>
					<span class="shrink-0 text-fg-subtle">{formatMs(h.ms)}</span>
				</div>
			{/each}
			<div class="mono flex items-baseline gap-3 py-1.5">
				<span class="w-5 text-fg-subtle">{resp.redirects.length + 1}</span>
				<span class="font-bold">final</span>
				<span class="{statusColor(resp.status)} w-9">{resp.status}</span>
				<span class="min-w-0 flex-1 break-all">{resp.url}</span>
			</div>
		{/if}
	</div>
{/if}

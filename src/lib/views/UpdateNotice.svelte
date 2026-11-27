<script lang="ts">
	import { openUrl } from '@tauri-apps/plugin-opener';
	import Icon from '$lib/ui/Icon.svelte';
	import { updates } from '$lib/state/updates.svelte';
</script>

{#if updates.available}
	{@const r = updates.available}
	{#if updates.lastError && updates.installing === false && updates.installable}
		<div class="border-t border-line px-3 py-1 text-[12px] text-delete">{updates.lastError}</div>
	{/if}
	<div class="flex shrink-0 items-center gap-3 border-t border-l-2 border-t-line border-l-cyan bg-input/60 px-3 py-1.5 text-[12px] [:root:not(.dark)_&]:border-l-cyan-deep">
		<span class="text-strong">knock {r.version} is available.</span>
		{#if updates.installable}
			<span class="text-fg-muted">{updates.installing ? `Downloading${updates.progress !== null ? ` ${updates.progress} %` : '…'} knock restarts when it is done.` : 'Signed update, ready to install.'}</span>
			<span class="flex-1"></span>
			{#if !updates.installing}
				<button class="font-bold text-accent hover:underline" onclick={() => updates.install()}>Install and restart</button>
				<button class="text-fg-muted hover:text-fg" onclick={() => openUrl(r.url)}>Release notes</button>
			{/if}
		{:else}
			<span class="text-fg-muted">Your version keeps working; updates come through your package manager or the download page.</span>
			<span class="flex-1"></span>
			<button class="font-bold text-accent hover:underline" onclick={() => openUrl(r.url)}>Download and release notes</button>
		{/if}
		<button class="text-fg-muted hover:text-fg" onclick={() => updates.skip()}>Skip this version</button>
		<button class="grid size-5 place-items-center text-fg-subtle hover:text-fg" title="Hide until next start" onclick={() => (updates.available = null)}><Icon name="x" size={11} /></button>
	</div>
{:else if updates.askNow}
	<div class="flex shrink-0 items-center gap-3 border-t border-l-2 border-t-line border-l-cyan bg-input/60 px-3 py-1.5 text-[12px] [:root:not(.dark)_&]:border-l-cyan-deep">
		<span class="text-strong">Tell you when a new knock is out?</span>
		<span class="text-fg-muted">Once a day knock asks GitHub for the latest release. Nothing about you or your requests is sent.</span>
		<span class="flex-1"></span>
		<button class="font-bold text-accent hover:underline" onclick={() => updates.choose(true)}>Yes, check daily</button>
		<button class="text-fg-muted hover:text-fg" onclick={() => updates.choose(false)}>No</button>
	</div>
{/if}

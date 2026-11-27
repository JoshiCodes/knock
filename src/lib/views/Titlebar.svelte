<script lang="ts">
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import Icon from '$lib/ui/Icon.svelte';
	import Mark from '$lib/ui/Mark.svelte';
	import EnvSwitcher from './EnvSwitcher.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { openDocs } from '$lib/help';

	const win = getCurrentWindow();
	let maximized = $state(false);

	$effect(() => {
		win.isMaximized().then((m) => (maximized = m));
		const un = win.onResized(async () => (maximized = await win.isMaximized()));
		return () => {
			un.then((f) => f());
		};
	});

	function onDown(e: MouseEvent) {
		if (e.button !== 0) return;
		if ((e.target as HTMLElement).closest('button, input, select, a, [data-no-drag]')) return;
		if (e.detail === 2) win.toggleMaximize();
		else win.startDragging();
	}
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<header class="flex h-10 shrink-0 items-center gap-3 border-b border-line bg-titlebar pl-3" onmousedown={onDown}>
	<div class="flex items-center gap-2 text-cyan [:root:not(.dark)_&]:text-cyan-deep">
		<Mark size={18} />
		<span class="text-[15px] font-bold tracking-tight text-strong">knock</span>
	</div>

	<div class="ml-3 flex items-center gap-1">
		{#if ws.focusCol}
			<EnvSwitcher col={ws.focusCol} />
		{/if}
	</div>

	<div class="flex-1"></div>

	<button
		class="flex h-7 items-center gap-2 rounded-sm px-2 text-fg-subtle hover:bg-hover hover:text-fg"
		title="Find requests, environments and actions (Ctrl+K)"
		onclick={() => (ws.paletteOpen = true)}
	>
		<Icon name="search" size={13} />
		<span class="text-[12px]">Search</span>
		<span class="mono text-[11px] text-fg-subtle/80">Ctrl K</span>
	</button>

	<div class="flex items-center">
		<button
			class="grid size-8 place-items-center text-fg-muted hover:text-fg"
			title={ws.layout === 'columns' ? 'Response below request' : 'Response beside request'}
			onclick={() => ws.setLayout(ws.layout === 'columns' ? 'rows' : 'columns')}
		>
			<Icon name={ws.layout === 'columns' ? 'columns' : 'rows'} />
		</button>
		<button
			class="grid size-8 place-items-center text-fg-muted hover:text-fg"
			title={ws.maskSecrets ? 'Secrets are masked. Click to show them' : 'Secrets are shown. Click to mask them'}
			onclick={() => ws.setMask(!ws.maskSecrets)}
		>
			<Icon name={ws.maskSecrets ? 'eye-off' : 'eye'} />
		</button>
		<button
			class="grid size-8 place-items-center text-fg-muted hover:text-fg"
			title="Documentation (F1)"
			onclick={() => openDocs()}
		>
			<Icon name="help" />
		</button>
		<button
			class="grid size-8 place-items-center text-fg-muted hover:text-fg"
			title="Settings"
			onclick={() => ws.openSpecial('settings', null, null, 'Settings')}
		>
			<Icon name="settings" />
		</button>
		<div class="ml-2 flex h-10">
			<button class="grid w-11 place-items-center text-fg-muted hover:bg-hover hover:text-fg" title="Minimize" onclick={() => win.minimize()}>
				<Icon name="minus" size={13} />
			</button>
			<button class="grid w-11 place-items-center text-fg-muted hover:bg-hover hover:text-fg" title={maximized ? 'Restore' : 'Maximize'} onclick={() => win.toggleMaximize()}>
				<Icon name={maximized ? 'restore' : 'window'} size={12} />
			</button>
			<button class="grid w-11 place-items-center text-fg-muted hover:bg-delete hover:text-white" title="Close" onclick={() => win.close()}>
				<Icon name="x" size={13} />
			</button>
		</div>
	</div>
</header>

<script lang="ts">
	import { Modal, Button, Field, Input } from '@joshicodes/cock';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import ImportDialog from './ImportDialog.svelte';
	import RunnerDialog from './RunnerDialog.svelte';
	import CodeDialog from './CodeDialog.svelte';
	import SaveHistoryDialog from './SaveHistoryDialog.svelte';

	let d = $derived(dialogs.current);
	let open = $derived(!!d);
	let promptValue = $state('');
	let colName = $state('');
	let colPath = $state('');

	$effect(() => {
		if (d?.kind === 'prompt') promptValue = d.value;
		if (d?.kind === 'new-collection') {
			colName = '';
			colPath = '';
		}
	});

	function finishConfirm(ok: boolean) {
		const c = dialogs.current;
		dialogs.current = null;
		if (c?.kind === 'confirm') c.resolve(ok);
	}
	function finishPrompt(v: string | null) {
		const c = dialogs.current;
		dialogs.current = null;
		if (c?.kind === 'prompt') c.resolve(v);
	}

	// The modal focuses its first button (Cancel); move focus to the action instead.
	$effect(() => {
		if (d?.kind !== 'confirm') return;
		const t = setTimeout(() => document.querySelector<HTMLElement>('[role="dialog"] [data-confirm]')?.focus(), 30);
		return () => clearTimeout(t);
	});

	// Enter confirms, unless a button has focus (then the button decides). Capture
	// phase, so the sidebar that opened the dialog does not see the key too.
	function confirmKey(e: KeyboardEvent) {
		if (d?.kind !== 'confirm' || e.key !== 'Enter' || e.isComposing) return;
		if (document.activeElement instanceof HTMLButtonElement && document.activeElement.closest('[role="dialog"]')) return;
		e.preventDefault();
		e.stopPropagation();
		finishConfirm(true);
	}

	async function pickFolder() {
		const dir = await openDialog({ directory: true, title: 'Folder for the new collection' });
		if (typeof dir === 'string') {
			colPath = dir;
			if (!colName) colName = dir.split('/').pop() ?? '';
		}
	}

	async function createCollection() {
		if (!colPath || !colName.trim()) return;
		const c = await ws.create(colPath, colName.trim());
		if (c) dialogs.current = null;
	}
</script>

<svelte:window onkeydowncapture={confirmKey} />

{#if d?.kind === 'confirm'}
	<Modal {open} title={d.title} description={d.body} size="sm" onclose={() => finishConfirm(false)}>
		{#snippet footer()}
			<div class="flex w-full justify-end gap-2">
				<Button variant="ghost" onclick={() => finishConfirm(false)}>Cancel</Button>
				<Button data-confirm variant={/delete|clear|discard/i.test(d.action) ? 'danger' : 'solid'} onclick={() => finishConfirm(true)}>{d.action}</Button>
			</div>
		{/snippet}
	</Modal>
{:else if d?.kind === 'prompt'}
	<Modal {open} title={d.title} size="sm" onclose={() => finishPrompt(null)}>
		<Field label={d.label}>
			{#snippet children(attrs)}
				<Input {...attrs} bind:value={promptValue} onkeydown={(e: KeyboardEvent) => e.key === 'Enter' && finishPrompt(promptValue)} />
			{/snippet}
		</Field>
		{#snippet footer()}
			<div class="flex w-full justify-end gap-2">
				<Button variant="ghost" onclick={() => finishPrompt(null)}>Cancel</Button>
				<Button onclick={() => finishPrompt(promptValue)}>{d.action}</Button>
			</div>
		{/snippet}
	</Modal>
{:else if d?.kind === 'new-collection'}
	<Modal {open} title="New collection" description="A collection is a folder. knock writes knock.yaml, an environments folder and a .gitignore for secrets into it." size="md" onclose={() => dialogs.close()}>
		<div class="flex flex-col gap-4">
			<Field label="Name">
				{#snippet children(attrs)}<Input {...attrs} bind:value={colName} placeholder="My API" />{/snippet}
			</Field>
			<Field label="Folder" description="Pick an empty folder, or one inside a git repository.">
				{#snippet children(attrs)}
					<div class="flex gap-2">
						<Input {...attrs} bind:value={colPath} class="mono flex-1" placeholder="/home/you/projects/my-api/knock" />
						<Button variant="outline" onclick={pickFolder}>Choose…</Button>
					</div>
				{/snippet}
			</Field>
		</div>
		{#snippet footer()}
			<div class="flex w-full justify-end gap-2">
				<Button variant="ghost" onclick={() => dialogs.close()}>Cancel</Button>
				<Button onclick={createCollection} disabled={!colPath || !colName.trim()}>Create</Button>
			</div>
		{/snippet}
	</Modal>
{:else if d?.kind === 'import'}
	<ImportDialog />
{:else if d?.kind === 'runner'}
	<RunnerDialog col={d.col} folder={d.folder} />
{:else if d?.kind === 'code'}
	<CodeDialog tabKey={d.tabKey} />
{:else if d?.kind === 'save-history'}
	<SaveHistoryDialog entry={d.entry} />
{/if}

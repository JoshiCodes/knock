<script lang="ts">
	import { Modal, Button, Field, Input, toast } from '@joshicodes/cock';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import ImportDialog from './ImportDialog.svelte';
	import RunnerDialog from './RunnerDialog.svelte';
	import CodeDialog from './CodeDialog.svelte';
	import SaveHistoryDialog from './SaveHistoryDialog.svelte';
	import OpenapiUpdateDialog from './OpenapiUpdateDialog.svelte';
	import ChoiceList from '$lib/ui/ChoiceList.svelte';
	import SpecSource from '$lib/ui/SpecSource.svelte';
	import { api, errorText } from '$lib/api';

	let d = $derived(dialogs.current);
	let open = $derived(!!d);
	let promptValue = $state('');
	let colName = $state('');
	let colPath = $state('');
	let colStart = $state<'empty' | 'openapi'>('empty');
	let colSpec = $state('');
	let colBase = $state('');
	let colBusy = $state(false);

	const STARTS = [
		{ id: 'empty', name: 'Empty collection', what: 'Start with nothing and add requests as you go' },
		{ id: 'openapi', name: 'OpenAPI spec', what: 'Requests, environments and auth from a spec you can update from later' }
	];
	let colReady = $derived(!!colPath.trim() && (colStart === 'openapi' ? !!colSpec.trim() : !!colName.trim()));

	$effect(() => {
		if (d?.kind === 'prompt') promptValue = d.value;
		if (d?.kind === 'new-collection') {
			colName = '';
			colPath = '';
			colStart = 'empty';
			colSpec = '';
			colBase = '';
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
			if (!colName && colStart === 'empty') colName = dir.split('/').pop() ?? '';
		}
	}

	async function createCollection() {
		if (!colReady || colBusy) return;
		if (colStart === 'empty') {
			const c = await ws.create(colPath, colName.trim());
			if (c) dialogs.current = null;
			return;
		}
		colBusy = true;
		try {
			const [r, view] = await api.importSource(colSpec.trim(), colPath.trim(), colName.trim(), colBase.trim());
			ws.upsert(view);
			ws.focusCol = view.id;
			dialogs.current = null;
			const what = `${r.requests} requests in ${r.folders} folders${r.environments.length ? `, ${r.environments.length} environments` : ''}`;
			if (r.warnings.length) {
				const shown = r.warnings.slice(0, 3);
				if (r.warnings.length > shown.length) shown.push(`and ${r.warnings.length - shown.length} more`);
				toast.warning(`Created ${view.name} with ${r.warnings.length} ${r.warnings.length === 1 ? 'note' : 'notes'}`, { description: `${what}. ${shown.join('; ')}.`, duration: 12000 });
			} else {
				toast.success(`Created ${view.name}`, { description: `${what}.` });
			}
		} catch (e) {
			toast.error('Could not create collection', { description: errorText(e) });
		} finally {
			colBusy = false;
		}
	}

	// Enter creates, unless a button has focus.
	function createKey(e: KeyboardEvent) {
		if (e.key !== 'Enter' || e.isComposing || e.target instanceof HTMLButtonElement) return;
		e.preventDefault();
		createCollection();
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
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div class="flex flex-col gap-4" onkeydown={createKey}>
			<Field label="Start from">
				{#snippet children()}<ChoiceList bind:value={colStart} options={STARTS} label="Start from" />{/snippet}
			</Field>
			{#if colStart === 'openapi'}
				<Field label="Spec" description="A file, or a URL knock fetches once. You can update the collection from it later.">
					{#snippet children(attrs)}<SpecSource {...attrs} bind:value={colSpec} />{/snippet}
				</Field>
			{/if}
			<Field label="Name">
				{#snippet children(attrs)}<Input {...attrs} bind:value={colName} placeholder={colStart === 'openapi' ? "from the spec's title" : 'My API'} />{/snippet}
			</Field>
			{#if colStart === 'openapi'}
				<Field label="Base URL" description={'Every request uses {{baseUrl}}; this sets it in the local environment. Change it there any time.'}>
					{#snippet children(attrs)}<Input {...attrs} bind:value={colBase} class="mono" placeholder="from the spec's servers (or the URL's host)" spellcheck="false" />{/snippet}
				</Field>
			{/if}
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
				<Button onclick={createCollection} loading={colBusy} disabled={!colReady}>Create</Button>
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
{:else if d?.kind === 'openapi-update'}
	{#key d.col}<OpenapiUpdateDialog col={d.col} source={d.source} />{/key}
{/if}

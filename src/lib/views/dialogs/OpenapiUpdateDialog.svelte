<script lang="ts">
	import { Modal, Button, Field, Checkbox, Alert, Spinner, toast } from '@joshicodes/cock';
	import SpecSource from '$lib/ui/SpecSource.svelte';
	import { api, errorText } from '$lib/api';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import { ws } from '$lib/state/workspace.svelte';
	import { methodColor } from '$lib/request';
	import type { OpenapiOp, OpenapiPlan } from '$lib/types';

	let { col, source: given }: { col: string; source: string | null } = $props();

	let open = $state(true);
	let stored = $state<string | null>(null);
	let src = $state('');
	let plan = $state<OpenapiPlan | null>(null);
	let planned = $state(''); // the source the plan was made from
	let error = $state<string | null>(null);
	let planning = $state(false);
	let applying = $state(false);
	let deleteRemoved = $state(false);

	let root = $derived(ws.collection(col)?.root ?? '');
	let stale = $derived(!plan || src.trim() !== planned);
	let changes = $derived(plan ? plan.added.length + plan.updated.length + plan.removed.length + plan.environments.length : 0);

	// The dialog is created per collection, so the start is read once.
	async function init() {
		try {
			stored = (await api.openapiInfo(col)).source;
		} catch {
			stored = null;
		}
		src = given ?? stored ?? '';
		if (src) preview();
		else setTimeout(() => document.querySelector<HTMLInputElement>('[role="dialog"] input')?.focus(), 30);
	}
	init();

	// Null tells the backend to use the source it already knows.
	const arg = (s: string) => (s === stored ? null : s);

	async function preview() {
		const s = src.trim();
		if (!s || planning) return;
		planning = true;
		error = null;
		try {
			plan = await api.openapiPlan(col, arg(s));
			planned = s;
			deleteRemoved = false;
		} catch (e) {
			plan = null;
			error = errorText(e);
		} finally {
			planning = false;
		}
	}

	async function apply() {
		if (!plan || stale || applying) return;
		applying = true;
		try {
			const [done, view] = await api.openapiApply(col, arg(planned), deleteRemoved);
			ws.upsert(view);
			close();
			toast.success('Updated from spec', { description: summary(done) });
		} catch (e) {
			toast.error('Update failed', { description: errorText(e) });
		} finally {
			applying = false;
		}
	}

	function summary(p: OpenapiPlan) {
		const parts = [];
		if (p.added.length) parts.push(`${p.added.length} added`);
		if (p.updated.length) parts.push(`${p.updated.length} changed`);
		if (p.removed.length) parts.push(`${p.removed.length} ${deleteRemoved ? 'deleted' : 'kept and marked'}`);
		if (p.environments.length) parts.push(`${p.environments.length} environment ${p.environments.length === 1 ? 'change' : 'changes'}`);
		return parts.length ? parts.join(', ') : 'Nothing to change';
	}

	function close() {
		open = false;
		dialogs.current = null;
	}

	// Enter previews, or applies a fresh preview, unless a button has focus.
	function onKey(e: KeyboardEvent) {
		if (e.key !== 'Enter' || e.isComposing) return;
		if (document.activeElement instanceof HTMLButtonElement && document.activeElement.closest('[role="dialog"]')) return;
		e.preventDefault();
		e.stopPropagation();
		if (stale) preview();
		else apply();
	}
</script>

<svelte:window onkeydowncapture={onKey} />

<!-- Backticks in the backend's notes mark names: `sort`, `staging`. -->
{#snippet note(text: string)}
	{#each text.split('`') as part, i}{#if i % 2}<span class="mono text-[11.5px]">{part}</span>{:else}{part}{/if}{/each}
{/snippet}

{#snippet ops(title: string, list: OpenapiOp[], showChanges = false)}
	{#if list.length}
		<section>
			<h3 class="k-label mb-1.5">{title} <span class="text-fg-muted">{list.length}</span></h3>
			<ul class="flex flex-col">
				{#each list as op (op.id ?? `${op.method} ${op.path}`)}
					<li class="border-t border-line py-1.5 first:border-t-0">
						<div class="flex items-baseline gap-2">
							<span class="mono w-12 shrink-0 text-right text-[10.5px] font-bold {methodColor(op.method)}">{op.method.slice(0, 6)}</span>
							<span class="truncate text-fg">{op.name}</span>
							<span class="mono min-w-0 truncate text-[12px] text-fg-muted">{op.path}</span>
							{#if op.folder}<span class="ml-auto shrink-0 text-[12px] text-fg-subtle">{op.folder}</span>{/if}
						</div>
						{#if showChanges && op.changes.length}
							<ul class="mt-0.5 pl-14 text-[12px] text-soft">
								{#each op.changes as c}<li>{@render note(c)}</li>{/each}
							</ul>
						{/if}
					</li>
				{/each}
			</ul>
		</section>
	{/if}
{/snippet}

<Modal bind:open title="Update from OpenAPI" description="Brings the collection in line with the spec. Your examples, scripts and assertions stay." size="lg" onclose={close}>
	<div class="flex flex-col gap-5">
		<Field label="Spec" description={stored ? undefined : 'A file or a URL. knock remembers it for the next update.'}>
			{#snippet children(attrs)}<SpecSource {...attrs} bind:value={src} {root} onpick={preview} />{/snippet}
		</Field>

		{#if error}
			<Alert variant="danger" title="Could not read the spec">{error}</Alert>
		{:else if planning && !plan}
			<div class="flex items-center gap-2 py-6 text-fg-muted"><Spinner size="sm" /> Reading the spec…</div>
		{:else if plan}
			<div class="flex flex-col gap-5 {planning || stale ? 'opacity-60' : ''}">
				<div class="flex items-baseline gap-3">
					{#if plan.from_version || plan.to_version}
						<p class="text-fg">
							{#if plan.to_version !== plan.from_version}
								Version <span class="text-strong">{plan.from_version ?? 'unknown'}</span> <span class="text-fg-subtle">→</span> <span class="text-strong">{plan.to_version ?? 'unknown'}</span>
							{:else}
								Version <span class="text-strong">{plan.to_version}</span><span class="text-fg-muted">, the same as before</span>
							{/if}
						</p>
					{/if}
					{#if stale}<button class="ml-auto text-[12px] text-accent hover:underline" onclick={preview}>Preview this source</button>{/if}
				</div>

				{#if !changes}
					<p class="text-fg-muted">Nothing to update. The collection matches the spec.</p>
				{/if}

				<div class="k-scroll -mr-2 flex max-h-[44vh] flex-col gap-5 overflow-y-auto pr-2">
					{@render ops('Added', plan.added)}
					{@render ops('Changed', plan.updated, true)}
					{@render ops('No longer in the spec', plan.removed)}
					{#if plan.environments.length}
						<section>
							<h3 class="k-label mb-1.5">Environments</h3>
							{#each plan.environments as e}<p class="py-0.5 text-[12px] text-soft">{@render note(e)}</p>{/each}
						</section>
					{/if}
					{#if plan.warnings.length}
						<section>
							<h3 class="k-label mb-1.5">Warnings</h3>
							{#each plan.warnings as w}<p class="py-0.5 text-[12px] text-post">{@render note(w)}</p>{/each}
						</section>
					{/if}
					{#if plan.unchanged}
						<p class="text-[12px] text-fg-subtle">{plan.unchanged} unchanged</p>
					{/if}
				</div>

				{#if plan.removed.length}
					<Checkbox bind:checked={deleteRemoved} description="Otherwise they stay and get a note in their docs.">Delete requests that are no longer in the spec</Checkbox>
				{/if}
			</div>
		{/if}
	</div>
	{#snippet footer()}
		<div class="flex w-full justify-end gap-2">
			<Button variant="ghost" onclick={close}>Cancel</Button>
			{#if stale}
				<Button onclick={preview} loading={planning} disabled={!src.trim()}>Preview</Button>
			{:else}
				<Button onclick={apply} loading={applying} disabled={!changes}>Apply</Button>
			{/if}
		</div>
	{/snippet}
</Modal>

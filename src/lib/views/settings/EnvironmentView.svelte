<script lang="ts">
	import { plain } from '$lib/plain.svelte';
	import { toast, Switch, ColorPicker, Popover } from '@joshicodes/cock';
	import { invoke } from '@tauri-apps/api/core';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';
	import Icon from '$lib/ui/Icon.svelte';
	import VarInput from '$lib/ui/VarInput.svelte';
	import { api, errorText } from '$lib/api';
	import { ws } from '$lib/state/workspace.svelte';
	import { dialogs } from '$lib/state/dialogs.svelte';
	import type { Environment } from '$lib/types';

	let { col, env = $bindable() }: { col: string; env: string | null } = $props();

	let collection = $derived(ws.collection(col));

	interface Row {
		name: string;
		value: string;
		secret: boolean;
		description?: string;
		/** Where the secret currently comes from. */
		source?: 'envvar' | 'keyring' | 'file' | null;
		/** Secret value typed here; written to keyring or file on save. */
		newSecret?: string;
	}

	let data = $state<Environment | null>(null);
	let rows = $state<Row[]>([]);
	let saved = $state('');
	let secretTarget = $state<'keyring' | 'file'>((localStorage.getItem('knock.secretTarget') as 'keyring' | 'file') ?? 'keyring');

	async function load(id: string) {
		const e = await api.envGet(col, id);
		const secrets = await api.envSecrets(col, id).catch(() => []);
		data = e;
		rows = Object.entries(e.vars).map(([name, v]) => {
			const o = typeof v === 'object' ? v : { value: v };
			const s = secrets.find((x) => x.name === name);
			return { name, value: o.value ?? '', secret: !!o.secret, description: o.description, source: s?.source ?? null };
		});
		saved = snap();
	}

	$effect(() => {
		if (env) load(env);
		else data = null;
	});

	function snap() {
		return JSON.stringify({ data, rows });
	}
	let dirty = $derived(data ? JSON.stringify({ data, rows }) !== saved : false);

	async function save() {
		if (!env || !data) return;
		const vars: Environment['vars'] = {};
		for (const r of rows) {
			if (!r.name) continue;
			vars[r.name] = r.secret ? { secret: true, ...(r.description ? { description: r.description } : {}) } : r.description ? { value: r.value, description: r.description } : r.value;
		}
		try {
			for (const r of rows) {
				if (r.secret && r.newSecret !== undefined && r.name) {
					await api.secretSet(col, env, r.name, r.newSecret, secretTarget);
				}
			}
			ws.upsert(await api.envSave(col, env, { ...(plain(data)), vars }));
			toast.success('Environment saved');
			await load(env);
		} catch (e) {
			toast.error('Could not save', { description: errorText(e) });
		}
	}

	async function create() {
		const name = await dialogs.prompt('New environment', 'Name', '', 'Create');
		if (!name?.trim()) return;
		const id = name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'env';
		try {
			ws.upsert(await api.envSave(col, id, { name: name.trim(), vars: {} }));
			env = id;
			ws.setEnv(col, id);
		} catch (e) {
			toast.error('Could not create', { description: errorText(e) });
		}
	}

	async function duplicateEnv() {
		if (!env || !data) return;
		const name = await dialogs.prompt('Duplicate environment', 'Name of the copy', `${data.name ?? env} copy`, 'Duplicate');
		if (!name?.trim()) return;
		const id = name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
		ws.upsert(await api.envSave(col, id, { ...(plain(data)), name: name.trim() }));
		env = id;
	}

	async function remove() {
		if (!env) return;
		if (!(await dialogs.confirm(`Delete environment "${data?.name ?? env}"?`, 'The file and its secrets file are removed. Keyring entries stay.', 'Delete'))) return;
		ws.upsert(await api.envDelete(col, env));
		env = collection?.environments.find((e) => e.id !== env)?.id ?? null;
	}

	async function importEnv() {
		const p = await openDialog({ title: 'Postman environment', filters: [{ name: 'JSON', extensions: ['json'] }] });
		if (typeof p !== 'string') return;
		try {
			ws.upsert(await invoke('import_environment', { col, source: p }));
			toast.success('Environment imported', { description: 'Secret values went to the gitignored secrets file.' });
		} catch (e) {
			toast.error('Import failed', { description: errorText(e) });
		}
	}

	function onKey(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key === 's') {
			e.preventDefault();
			e.stopPropagation();
			save();
		}
	}

	const sourceLabel = { envvar: 'from KNOCK_SECRET_ env var', keyring: 'in keyring', file: 'in secrets file' } as const;
</script>

<svelte:window onkeydowncapture={onKey} />

<div class="flex h-full">
	<aside class="flex w-56 shrink-0 flex-col border-r border-line bg-sidebar">
		<div class="k-label flex h-9 items-center px-3">{collection?.name} environments</div>
		<div class="k-scroll flex-1">
			{#each collection?.environments ?? [] as e (e.id)}
				<button class="flex w-full items-center gap-2 px-3 py-1.5 text-left {env === e.id ? 'bg-hover text-strong' : 'text-fg-muted hover:bg-hover/50'}" onclick={() => (env = e.id)}>
					<span class="size-2.5 shrink-0 rounded-sm" style:background={e.color ?? 'transparent'} style:outline={e.color ? '' : '1px solid var(--k-line)'}></span>
					<span class="flex-1 truncate">{e.name}</span>
					{#if e.protected}<Icon name="lock" size={11} class="text-post" />{/if}
					{#if ws.env(col) === e.id}<span class="text-[10.5px] text-fg-subtle">active</span>{/if}
				</button>
			{/each}
		</div>
		<button class="flex items-center gap-2 border-t border-line px-3 py-2 text-accent hover:bg-hover/50" onclick={create}><Icon name="plus" size={12} />New environment</button>
		<button class="flex items-center gap-2 border-t border-line px-3 py-2 text-fg-muted hover:bg-hover/50 hover:text-fg" onclick={importEnv}><Icon name="download" size={12} />Import Postman environment</button>
	</aside>

	<div class="k-scroll min-w-0 flex-1">
		{#if data && env}
			<div class="mx-auto flex max-w-4xl flex-col gap-6 px-6 py-6">
				<div class="flex items-center gap-3">
					<Popover placement="bottom-start">
						{#snippet trigger(attrs)}
							<button {...attrs} class="size-7 shrink-0 rounded border border-line" style:background={data!.color ?? 'transparent'} title="Color"></button>
						{/snippet}
						<div class="flex flex-col gap-2 p-1">
							<ColorPicker value={data.color ?? '#F5B85C'} onchange={(v) => (data!.color = v)} swatches={['#2EC4F1', '#7CF29A', '#F5B85C', '#FF5C5C', '#B8A1FF', '#F59FD0']} />
							<button class="text-[12px] text-fg-muted hover:text-fg" onclick={() => (data!.color = undefined)}>No color</button>
						</div>
					</Popover>
					<input class="min-w-0 flex-1 rounded bg-transparent px-1 text-[20px] font-bold text-strong outline-none hover:bg-input focus:bg-input" bind:value={() => data!.name ?? env!, (v) => (data!.name = v)} />
					<button class="rounded px-3 py-1.5 text-fg-muted hover:text-fg" onclick={duplicateEnv}>Duplicate</button>
					<button class="rounded px-3 py-1.5 text-fg-muted hover:text-delete" onclick={remove}>Delete</button>
					{#if dirty}<button class="rounded bg-accent px-4 py-1.5 font-bold text-accent-fg hover:bg-accent-hover" onclick={save} title="Save (Ctrl+S)">Save</button>{:else}<span class="px-4 py-1.5 text-fg-subtle">Saved</span>{/if}
				</div>
				<div class="mono -mt-4 text-[12px] text-fg-subtle">environments/{env}.yaml</div>

				{#if ws.env(col) !== env}
					<div class="flex items-center gap-3 border-l-2 border-post bg-post/8 py-2.5 pl-4 pr-3">
						<Icon name="alert" size={14} class="text-post" />
						<span class="flex-1 text-fg">
							Not active. Requests use {ws.env(col) ? `"${collection?.environments.find((e) => e.id === ws.env(col))?.name}"` : 'no environment'}, so these variables do not apply yet.
						</span>
						<button class="rounded bg-accent px-3 py-1 text-[12px] font-bold text-accent-fg hover:bg-accent-hover" onclick={() => ws.setEnv(col, env)}>Use this environment</button>
					</div>
				{/if}

				<div class="flex items-center gap-4 border-y border-line py-3">
					<div class="flex-1">
						<div>Protected</div>
						<div class="text-[12px] text-fg-subtle">Shows a banner while active and asks before DELETE and PUT</div>
					</div>
					<Switch checked={!!data.protected} onchange={(v) => (data!.protected = v || undefined)} aria-label="Protected" />
				</div>

				<div>
					<div class="mb-1.5 flex items-center gap-3">
						<span class="k-label flex-1">Variables</span>
						<span class="text-[12px] text-fg-subtle">New secret values go to</span>
						<select
							class="k-field !w-auto !border-line !bg-input !font-sans text-[12px]"
							bind:value={secretTarget}
							onchange={() => localStorage.setItem('knock.secretTarget', secretTarget)}
						>
							<option value="keyring">System keyring</option>
							<option value="file">{env}.secrets.yaml (gitignored)</option>
						</select>
					</div>
					<div class="flex flex-col text-[12.5px]">
						{#each [...rows, null] as r, i (i)}
							<div class="group flex items-center gap-1 border-b border-line/60 py-0.5">
								<div class="flex w-[30%] min-w-0">
									<VarInput boxed
										value={r?.name ?? ''}
										placeholder="name"
										oninput={(v) => {
											if (!r) rows.push({ name: v, value: '', secret: false });
											else r.name = v;
										}}
									/>
								</div>
								<div class="flex min-w-0 flex-1 items-center">
									{#if r?.secret}
										<input
											type="password"
											class="k-field mono !border-line !bg-input"
											placeholder={r.source ? `•••••• ${sourceLabel[r.source]}` : 'not set: type a value'}
											value={r.newSecret ?? ''}
											oninput={(e) => (r.newSecret = (e.currentTarget as HTMLInputElement).value)}
										/>
									{:else}
										<VarInput boxed
											value={r?.value ?? ''}
											placeholder="value"
											oninput={(v) => {
												if (!r) rows.push({ name: '', value: v, secret: false });
												else r.value = v;
											}}
										/>
									{/if}
								</div>
								{#if r}
									<label class="flex shrink-0 items-center gap-1 px-2 text-[11.5px] {r.secret ? 'text-post' : 'text-fg-subtle'}" title="Secret values never go into the environment file">
										<input
											type="checkbox"
											class="size-3 accent-[var(--knock-cyan)]"
											checked={r.secret}
											onchange={(e) => {
												r.secret = (e.currentTarget as HTMLInputElement).checked;
												if (r.secret && r.value) {
													r.newSecret = r.value;
													r.value = '';
												}
											}}
										/>secret
									</label>
									<button class="grid size-6 place-items-center text-fg-subtle opacity-0 hover:text-delete group-hover:opacity-100" onclick={() => rows.splice(i, 1)} title="Remove"><Icon name="x" size={12} /></button>
								{:else}
									<span class="w-[86px]"></span>
								{/if}
							</div>
						{/each}
					</div>
					<p class="mt-3 text-[12px] text-fg-subtle">
						Use a variable as <code class="mono text-soft">{'{{name}}'}</code>. Secrets are read from <code class="mono">KNOCK_SECRET_NAME</code> first (for CI), then the keyring, then the secrets file.
					</p>
				</div>
			</div>
		{:else}
			<div class="grid h-full place-items-center text-fg-muted">
				<div class="text-center">
					<p>No environment selected.</p>
					<button class="mt-2 text-accent hover:underline" onclick={create}>Create one</button>
				</div>
			</div>
		{/if}
	</div>
</div>

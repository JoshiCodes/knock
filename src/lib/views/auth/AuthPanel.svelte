<script lang="ts">
	import VarInput from '$lib/ui/VarInput.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { api } from '$lib/api';
	import { ws, type Tab } from '$lib/state/workspace.svelte';
	import type { Auth, AuthConfig, Json, Preview, Request } from '$lib/types';
	import OAuthConfig from './OAuthConfig.svelte';
	import { AUTH_TYPES, authFields, type Field } from './types';

	interface Props {
		auth: Auth;
		tab?: Tab;
		level: 'request' | 'folder' | 'collection';
		col?: string | null;
	}
	let { auth = $bindable(), tab, level, col = null }: Props = $props();

	let kind = $derived(typeof auth === 'string' ? auth : auth.type);
	let cfg = $derived(typeof auth === 'object' ? auth : null);
	let fields = $derived(cfg ? authFields(cfg.type) : []);

	function setKind(k: string) {
		if (k === 'inherit' || k === 'none') {
			auth = k;
			return;
		}
		const prev = typeof auth === 'object' ? auth : null;
		const next: AuthConfig = { type: k };
		// Keep values of fields that exist in both types (username, token, …).
		for (const f of authFields(k)) {
			if (prev && prev[f.key] !== undefined) next[f.key] = prev[f.key];
			else if (f.default !== undefined) next[f.key] = f.default;
		}
		auth = next;
	}

	function str(key: string): string {
		const v = cfg?.[key];
		return v === undefined || v === null ? '' : typeof v === 'string' ? v : JSON.stringify(v);
	}
	function set(key: string, v: Json | undefined) {
		if (!cfg) return;
		if (v === '' || v === undefined) delete cfg[key];
		else cfg[key] = v;
	}

	let preview = $state<Preview | null>(null);
	let previewTimer: ReturnType<typeof setTimeout>;
	$effect(() => {
		if (!tab?.draft || level !== 'request') return;
		const snapshot = JSON.stringify(tab.draft);
		const env = ws.env(tab.col);
		clearTimeout(previewTimer);
		previewTimer = setTimeout(async () => {
			try {
				preview = await api.preview({ col: tab.col, request_id: tab.id, request: JSON.parse(snapshot) as Request, env });
			} catch (e) {
				preview = { request: null, auth: { kind: '', origin: null, source: null, steps: [], sent: [], warnings: [], flow_id: null }, missing: [], error: String(e) };
			}
		}, 250);
	});

	const fieldVisible = (f: Field) => !f.when || f.when(cfg ?? { type: '' });
	const mask = (v: string) => (ws.maskSecrets ? '••••••' : v);
</script>

<div class="flex flex-col gap-4 p-3">
	<div class="flex items-center gap-3">
		<span class="w-28 shrink-0 text-fg-muted">Type</span>
		<select class="k-field !w-64 !border-line !bg-input !font-sans" value={kind} onchange={(e) => setKind((e.currentTarget as HTMLSelectElement).value)}>
			{#if level !== 'collection'}<option value="inherit">Inherit from {level === 'request' ? 'folder / collection' : 'collection'}</option>{/if}
			<option value="none">No auth</option>
			{#each AUTH_TYPES as t}<option value={t.id}>{t.label}</option>{/each}
		</select>
	</div>

	{#if cfg?.type === 'oauth2' || cfg?.type === 'oidc'}
		<OAuthConfig cfg={cfg} {tab} col={tab?.col ?? col} />
	{:else if cfg}
		{#each fields.filter(fieldVisible) as f (f.key)}
			<div class="flex items-start gap-3">
				<label class="w-28 shrink-0 pt-1.5 text-fg-muted" for="auth-{f.key}">{f.label}</label>
				<div class="flex min-w-0 max-w-xl flex-1 flex-col gap-1">
					{#if f.kind === 'select'}
						<select id="auth-{f.key}" class="k-field !w-64 !border-line !bg-input !font-sans" value={str(f.key) || String(f.default ?? '')} onchange={(e) => set(f.key, (e.currentTarget as HTMLSelectElement).value)}>
							{#each f.options ?? [] as o}<option value={o.value}>{o.label}</option>{/each}
						</select>
					{:else if f.kind === 'bool'}
						<label class="flex items-center gap-2 pt-1">
							<input type="checkbox" class="size-3.5 accent-[var(--knock-cyan)]" checked={cfg[f.key] === undefined ? !!f.default : !!cfg[f.key]} onchange={(e) => set(f.key, (e.currentTarget as HTMLInputElement).checked)} />
							<span class="text-[12px] text-fg-muted">{f.help ?? ''}</span>
						</label>
					{:else if f.kind === 'textarea'}
						<textarea id="auth-{f.key}" class="k-field mono h-28 !border-line !bg-input" value={str(f.key)} oninput={(e) => set(f.key, (e.currentTarget as HTMLTextAreaElement).value)} placeholder={f.placeholder}></textarea>
					{:else}
						<div class="flex rounded border border-line bg-input">
							<VarInput value={str(f.key)} secret={f.secret} placeholder={f.placeholder} oninput={(v) => set(f.key, v)} />
						</div>
					{/if}
					{#if f.help && f.kind !== 'bool'}<span class="text-[11.5px] text-fg-subtle">{f.help}</span>{/if}
					{#if f.secret && str(f.key) && !str(f.key).includes('{{')}
						<span class="flex items-center gap-1 text-[11.5px] text-post"><Icon name="alert" size={11} />This value would be saved in the request file. Use <code class="mono">{`{{secret.${f.key}}}`}</code> and store it in the keyring.</span>
					{/if}
				</div>
			</div>
		{/each}
	{:else if kind === 'inherit'}
		<p class="text-fg-muted">Uses the auth of the closest folder, or of the collection.</p>
	{/if}

	{#if level === 'request' && preview}
		<div class="mt-2 border-t border-line pt-3">
			<div class="k-label mb-2">What will be sent</div>
			{#if preview.error}
				<p class="text-delete">{preview.error}</p>
			{:else}
				{#if preview.auth.origin && preview.auth.kind !== 'none'}
					<p class="mb-2 text-[12px] text-fg-muted">
						{preview.auth.kind} auth from the {preview.auth.origin}{preview.auth.origin !== 'request' ? ` (${preview.auth.source})` : ''}
					</p>
				{/if}
				{#each preview.auth.sent as s}
					<div class="mono flex gap-2 py-0.5 text-[12px]">
						<span class="text-fg-subtle">{s.location}</span>
						<span class="text-get">{s.name}</span>
						<span class="min-w-0 break-all text-fg">{mask(s.value)}</span>
					</div>
				{/each}
				{#each preview.auth.warnings as w}
					<p class="flex items-center gap-1.5 py-0.5 text-[12px] text-post"><Icon name="alert" size={12} />{w}</p>
				{/each}
				{#each preview.auth.steps.filter((s) => s.status === 'error') as s}
					<p class="py-0.5 text-[12px] text-delete">{s.title}: {s.summary}</p>
				{/each}
				{#if preview.auth.kind === 'none' || !preview.auth.kind}
					<p class="text-[12px] text-fg-subtle">No auth is attached.</p>
				{/if}
			{/if}
		</div>
	{/if}
</div>

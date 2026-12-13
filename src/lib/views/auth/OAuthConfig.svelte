<script lang="ts">
	import { onMount } from 'svelte';
	import { listen } from '@tauri-apps/api/event';
	import { openUrl } from '@tauri-apps/plugin-opener';
	import { CopyButton, TagInput, Switch, toast } from '@joshicodes/cock';
	import Icon from '$lib/ui/Icon.svelte';
	import VarInput from '$lib/ui/VarInput.svelte';
	import KeyValueTable from '$lib/ui/KeyValueTable.svelte';
	import TokenInspector from './TokenInspector.svelte';
	import AuthDebugView from './AuthDebugView.svelte';
	import { oauthApi, errorText, type OauthStatus, type FlowRecord } from '$lib/api';
	import { ws, type Tab } from '$lib/state/workspace.svelte';
	import { newRequest } from '$lib/request';
	import { plain } from '$lib/plain.svelte';
	import type { AuthConfig, AuthDebug, Json, KeyValue, Step } from '$lib/types';
	import { RelativeTime } from '@joshicodes/cock';

	let { cfg, tab, col }: { cfg: AuthConfig; tab?: Tab; col?: string | null } = $props();

	let colId = $derived(tab?.col ?? col ?? null);
	let status = $state<OauthStatus | null>(null);
	let busy = $state<string | null>(null);
	let live = $state<Step[]>([]);
	let lastRun = $state<{ steps: Step[]; warnings: string[] } | null>(null);
	let device = $state<{ uri: string; code: string; complete: string | null } | null>(null);
	let awaiting = $state(false);
	let pasted = $state('');
	let shownFlow = $state<FlowRecord | null>(null);
	let discovered = $state<Record<string, string | string[]>>({});

	const str = (k: string) => {
		const v = cfg[k];
		return v === undefined || v === null ? '' : String(v);
	};
	const set = (k: string, v: Json | undefined) => {
		if (v === '' || v === undefined || v === null) delete cfg[k];
		else cfg[k] = v;
	};

	function args() {
		return {
			col: colId,
			request_id: tab?.id ?? null,
			request: plain(tab?.draft ?? newRequest()),
			env: ws.env(colId),
			cfg: plain(cfg)
		};
	}

	let timer: ReturnType<typeof setTimeout>;
	async function refreshStatus() {
		try {
			status = await oauthApi.status(args());
		} catch {
			status = null;
		}
	}
	$effect(() => {
		JSON.stringify(cfg);
		ws.env(colId);
		clearTimeout(timer);
		timer = setTimeout(refreshStatus, 200);
	});

	onMount(() => {
		const subs = [
			listen<{ key: string; step: Step }>('oauth-progress', (e) => {
				if (status && e.payload.key !== status.key) return;
				const i = live.findIndex((s) => s.id === e.payload.step.id);
				if (i >= 0) live[i] = e.payload.step;
				else live.push(e.payload.step);
			}),
			listen<{ key: string; uri: string; code: string; complete: string | null }>('oauth-device', (e) => {
				if (!status || e.payload.key === status.key) device = e.payload;
			}),
			listen<string>('oauth-awaiting', (e) => {
				if (!status || e.payload === status.key) awaiting = true;
			})
		];
		return () => subs.forEach((p) => p.then((f) => f()));
	});

	async function run(what: Parameters<typeof oauthApi.run>[1]) {
		busy = what;
		live = [];
		device = null;
		lastRun = null;
		try {
			const r = await oauthApi.run(args(), what);
			lastRun = r;
			if (what === 'discovery') {
				const d = r.steps.find((s) => s.id === 'discovery')?.data;
				if (d && typeof d === 'object' && !Array.isArray(d)) discovered = d as Record<string, string | string[]>;
			}
			if (r.ok && what === 'login') toast.success('Logged in');
		} catch (e) {
			toast.error('OAuth action failed', { description: errorText(e) });
		} finally {
			busy = null;
			awaiting = false;
			device = null;
			refreshStatus();
		}
	}

	/** Stops the running flow; the login lock and the callback port are freed at once. */
	async function cancel() {
		await oauthApi.cancel(status?.key);
		awaiting = false;
		device = null;
	}

	async function sendPasted() {
		if (!pasted.trim()) return;
		await oauthApi.callback(pasted.trim());
		pasted = '';
		awaiting = false;
	}

	let grant = $derived(str('grant') || 'authorization_code');
	let mode = $derived(str('redirect_mode') || 'loopback');
	let scopes = $derived(str('scopes').split(/[\s,]+/).filter(Boolean));
	let scopeSuggestions = $derived(((discovered.scopes_supported as string[]) ?? []).filter((s) => !scopes.includes(s)));
	let redirect = $derived(status?.redirect_uri ?? '');
	let isLocalhost = $derived(redirect.includes('//localhost'));

	let authParams = $state<KeyValue[]>([]);
	let tokenParams = $state<KeyValue[]>([]);
	$effect(() => {
		authParams = Object.entries((cfg.authorize_params as Record<string, string>) ?? {}).map(([name, value]) => ({ name, value: String(value) }));
		tokenParams = Object.entries((cfg.token_params as Record<string, string>) ?? {}).map(([name, value]) => ({ name, value: String(value) }));
	});
	const toObj = (rows: KeyValue[]) => {
		const o = Object.fromEntries(rows.filter((r) => r.name && r.enabled !== false).map((r) => [r.name, r.value]));
		return Object.keys(o).length ? o : undefined;
	};

	const PROMPTS: [string, string][] = [
		['', 'Provider default'],
		['login', 'login: ask for credentials again'],
		['consent', 'consent: show the consent screen'],
		['select_account', 'select_account: pick an account'],
		['login consent', 'login consent: both'],
		['none', 'none: silent, fail if interaction is needed']
	];
	let promptValue = $derived(((cfg.authorize_params as Record<string, string> | undefined)?.prompt ?? '').trim());
	let authMethodUnsupported = $derived.by(() => {
		const supported = discovered.token_endpoint_auth_methods as string[] | undefined;
		if (!supported?.length) return false;
		const m = str('client_auth') || 'basic';
		const name = m === 'basic' ? 'client_secret_basic' : m === 'post' ? 'client_secret_post' : m;
		return !supported.includes(name);
	});

	let promptUnsupported = $derived.by(() => {
		const supported = discovered.prompt_values_supported as string[] | undefined;
		return !!supported?.length && promptValue.split(/\s+/).some((p) => !supported.includes(p));
	});
	function setPrompt(v: string) {
		const params = { ...((cfg.authorize_params as Record<string, string>) ?? {}) };
		if (v) params.prompt = v;
		else delete params.prompt;
		set('authorize_params', Object.keys(params).length ? params : undefined);
	}

	let expiresIn = $derived(status?.token?.expires_at ? status.token.expires_at - Math.floor(Date.now() / 1000) : null);
	let showAdvanced = $state(false);

	const asDebug = (steps: Step[], warnings: string[]): AuthDebug => ({ kind: str('type'), origin: null, source: null, steps, sent: [], warnings, flow_id: null });

	const disc = (k: string) => (typeof discovered[k] === 'string' ? (discovered[k] as string) : '');
</script>

{#snippet row(label: string, help?: string)}
	<span class="w-36 shrink-0 pt-1.5 text-fg-muted" title={help}>{label}</span>
{/snippet}

{#snippet field(key: string, label: string, placeholder = '', secret = false, help = '')}
	<div class="flex items-start gap-3">
		{@render row(label)}
		<div class="flex min-w-0 max-w-xl flex-1 flex-col gap-1">
			<div class="flex rounded border border-line bg-input">
				<VarInput value={str(key)} {placeholder} {secret} oninput={(v) => set(key, v)} />
			</div>
			{#if help}<span class="text-[11.5px] text-fg-subtle">{help}</span>{/if}
			{#if secret && str(key) && !str(key).includes('{{')}
				<span class="flex items-center gap-1 text-[11.5px] text-post"><Icon name="alert" size={11} />Stored in the request file. Use <code class="mono">{`{{secret.${key}}}`}</code> instead.</span>
			{/if}
		</div>
	</div>
{/snippet}

<div class="flex flex-col gap-4">
	{#if grant === 'authorization_code'}
		<div class="border-l-2 border-cyan bg-input/60 py-2.5 pl-4 pr-3 [:root:not(.dark)_&]:border-cyan-deep">
			<div class="flex items-center gap-2">
				<span class="k-label">Redirect URI</span>
				<span class="flex-1"></span>
				<select class="k-field !w-auto !py-0.5 !font-sans text-[12px]" value={mode} onchange={(e) => set('redirect_mode', (e.currentTarget as HTMLSelectElement).value === 'loopback' ? undefined : (e.currentTarget as HTMLSelectElement).value)}>
					<option value="loopback">Loopback (127.0.0.1)</option>
					<option value="custom_scheme">knock:// link</option>
					<option value="manual">Paste by hand</option>
				</select>
			</div>
			{#if mode === 'manual'}
				<div class="mt-1.5 flex rounded border border-line bg-panel">
					<VarInput value={str('redirect_uri')} placeholder="https://your-app.example.com/oauth/callback" oninput={(v) => set('redirect_uri', v)} />
				</div>
				<p class="mt-1.5 text-[12px] text-fg-muted">The provider redirects to this page. Copy the URL from the browser (or the code it shows) into knock when asked.</p>
			{:else}
				<div class="mt-1 flex items-center gap-2">
					<code class="mono selectable min-w-0 flex-1 break-all text-[14px] text-strong">{redirect}</code>
					<CopyButton value={redirect} size="sm" />
				</div>
				<p class="mt-1.5 text-[12px] text-fg-muted">Register exactly this URL at the provider as an allowed redirect URI.</p>
				{#if isLocalhost}
					<p class="mt-1 flex items-center gap-1.5 text-[12px] text-post"><Icon name="alert" size={12} />localhost and 127.0.0.1 are different URLs for most providers. 127.0.0.1 is recommended.</p>
				{/if}
				{#if mode === 'loopback'}
					<div class="mt-2 flex items-center gap-2 text-[12px]">
						<span class="text-fg-muted">Port</span>
						<input class="k-field mono !w-24 !border-line !bg-panel" value={str('redirect_port') || '53127'} oninput={(e) => set('redirect_port', Number((e.currentTarget as HTMLInputElement).value) || undefined)} />
						<span class="text-fg-muted">Host</span>
						<select class="k-field !w-auto !border-line !bg-panel !font-sans" value={str('redirect_host') || '127.0.0.1'} onchange={(e) => set('redirect_host', (e.currentTarget as HTMLSelectElement).value === '127.0.0.1' ? undefined : 'localhost')}>
							<option>127.0.0.1</option>
							<option>localhost</option>
						</select>
						<span class="text-fg-muted">Path</span>
						<input class="k-field mono !w-32 !border-line !bg-panel" value={str('redirect_path') || '/callback'} oninput={(e) => set('redirect_path', (e.currentTarget as HTMLInputElement).value === '/callback' ? undefined : (e.currentTarget as HTMLInputElement).value)} />
					</div>
				{/if}
			{/if}
		</div>
	{/if}

	<div class="flex items-start gap-3">
		{@render row('Grant')}
		<select class="k-field !w-72 !border-line !bg-input !font-sans" value={grant} onchange={(e) => set('grant', (e.currentTarget as HTMLSelectElement).value === 'authorization_code' ? undefined : (e.currentTarget as HTMLSelectElement).value)}>
			<option value="authorization_code">Authorization code + PKCE</option>
			<option value="client_credentials">Client credentials</option>
			<option value="device_code">Device code</option>
			<option value="password">Password (deprecated)</option>
		</select>
	</div>

	<div class="flex items-start gap-3">
		{@render row('Issuer')}
		<div class="flex min-w-0 max-w-xl flex-1 flex-col gap-1">
			<div class="flex gap-2">
				<div class="flex min-w-0 flex-1 rounded border border-line bg-input">
					<VarInput value={str('issuer')} placeholder="https://sso.example.com/realms/main" oninput={(v) => set('issuer', v)} />
				</div>
				{#if busy === 'discovery'}
					<button class="rounded border border-line px-3 text-[12px] hover:border-delete hover:text-delete" onclick={cancel}>Cancel</button>
				{:else}
					<button class="rounded border border-line px-3 text-[12px] hover:border-border-strong disabled:opacity-40" disabled={!str('issuer') || !!busy} onclick={() => run('discovery')}>Discover</button>
				{/if}
			</div>
			<span class="text-[11.5px] text-fg-subtle">Endpoints, scopes and PKCE support come from /.well-known/openid-configuration. Leave empty to enter endpoints by hand.</span>
		</div>
	</div>

	{@render field('client_id', 'Client ID')}
	{#if str('client_auth') !== 'none' && str('client_auth') !== 'private_key_jwt'}
		{@render field('client_secret', 'Client secret', '{{secret.clientSecret}}', true)}
	{/if}
	<div class="flex items-start gap-3">
		{@render row('Client auth')}
		<select class="k-field !w-72 !border-line !bg-input !font-sans" value={str('client_auth') || 'basic'} onchange={(e) => set('client_auth', (e.currentTarget as HTMLSelectElement).value === 'basic' ? undefined : (e.currentTarget as HTMLSelectElement).value)}>
			<option value="basic">client_secret_basic (header)</option>
			<option value="post">client_secret_post (body)</option>
			<option value="private_key_jwt">private_key_jwt (signed assertion)</option>
			<option value="none">none (public client)</option>
		</select>
	</div>
	{#if authMethodUnsupported}
		<p class="-mt-2 ml-[156px] text-[12px] text-post">The provider does not list {str('client_auth') === 'private_key_jwt' ? 'private_key_jwt' : 'this method'} in token_endpoint_auth_methods_supported.</p>
	{/if}
	{#if str('client_auth') === 'private_key_jwt'}
		{@render field('private_key', 'Private key', '{{secret.privateKey}}', true, 'PEM text, best kept as a secret, or an absolute path to the key file. The public key must be registered for the client.')}
		<div class="flex items-start gap-3">
			{@render row('Algorithm')}
			<select class="k-field !w-72 !border-line !bg-input !font-sans" value={str('assertion_alg') || ''} onchange={(e) => set('assertion_alg', (e.currentTarget as HTMLSelectElement).value || undefined)}>
				<option value="">From the key (RS256 or ES256)</option>
				{#each ['RS256', 'RS384', 'RS512', 'PS256', 'PS384', 'PS512', 'ES256', 'ES384', 'EdDSA'] as a}<option>{a}</option>{/each}
			</select>
		</div>
		{@render field('key_id', 'Key ID', 'kid in the JWT header, optional')}
		{@render field('assertion_audience', 'Audience', 'token endpoint', false, 'aud of the assertion. Empty means the token endpoint, which most providers expect.')}
	{/if}

	<div class="flex items-start gap-3">
		{@render row('Scopes')}
		<div class="flex min-w-0 max-w-xl flex-1 flex-col gap-1.5">
			<TagInput value={scopes} placeholder="Add a scope…" onchange={(tags) => set('scopes', tags.join(' '))} />
			{#if scopeSuggestions.length}
				<div class="flex flex-wrap gap-1">
					{#each scopeSuggestions.slice(0, 16) as s}
						<button class="mono rounded border border-dashed border-line px-1.5 py-0.5 text-[11px] text-fg-muted hover:border-border-strong hover:text-fg" onclick={() => set('scopes', [...scopes, s].join(' '))}>+ {s}</button>
					{/each}
				</div>
			{/if}
		</div>
	</div>

	{#if grant === 'authorization_code'}
		<div class="flex items-start gap-3">
			{@render row('Prompt', 'Sent as prompt=')}
			<div class="flex flex-col gap-1">
				<select class="k-field !w-72 !border-line !bg-input !font-sans" value={promptValue} onchange={(e) => setPrompt((e.currentTarget as HTMLSelectElement).value)}>
					{#each PROMPTS as [v, label]}<option value={v}>{label}</option>{/each}
					{#if promptValue && !PROMPTS.some(([v]) => v === promptValue)}<option value={promptValue}>{promptValue}</option>{/if}
				</select>
				{#if promptValue && promptUnsupported}
					<span class="text-[11.5px] text-post">The provider does not list {promptValue} in prompt_values_supported.</span>
				{/if}
			</div>
		</div>
	{/if}

	{#if grant === 'password'}
		{@render field('username', 'Username')}
		{@render field('password', 'Password', '{{secret.password}}', true)}
		<p class="-mt-2 ml-[156px] text-[12px] text-post">The password grant is deprecated in OAuth 2.1. Use it only where nothing else works.</p>
	{/if}

	{#if !str('issuer') || showAdvanced}
		{#each [['authorize_url', 'Authorize URL', 'authorization_endpoint'], ['token_url', 'Token URL', 'token_endpoint'], ['device_url', 'Device URL', 'device_authorization_endpoint'], ['userinfo_url', 'UserInfo URL', 'userinfo_endpoint'], ['jwks_url', 'JWKS URL', 'jwks_uri'], ['introspection_url', 'Introspection URL', 'introspection_endpoint'], ['revocation_url', 'Revocation URL', 'revocation_endpoint'], ['end_session_url', 'Logout URL', 'end_session_endpoint']] as [k, label, d]}
			{#if (k !== 'authorize_url' || grant === 'authorization_code') && (k !== 'device_url' || grant === 'device_code')}
				{@render field(k, label, disc(d) || (str('issuer') ? 'from discovery' : ''))}
			{/if}
		{/each}
	{/if}

	<button class="ml-[156px] flex w-fit items-center gap-1 text-[12px] text-fg-muted hover:text-fg" onclick={() => (showAdvanced = !showAdvanced)}>
		<Icon name={showAdvanced ? 'chevron-down' : 'chevron-right'} size={11} />More settings
	</button>

	{#if showAdvanced}
		{@render field('audience', 'Audience', '', false, 'Sent as audience= (Auth0, some gateways)')}
		{@render field('resource', 'Resource', '', false, 'RFC 8707 resource indicator')}
		{#if grant === 'authorization_code'}
			<div class="flex items-center gap-3">
				{@render row('PKCE (S256)')}
				<Switch checked={cfg.pkce !== false} onchange={(v) => set('pkce', v ? undefined : false)} aria-label="PKCE" />
			</div>
			<div class="flex items-start gap-3">
				{@render row('Login parameters', 'prompt, login_hint, acr_values, …')}
				<div class="min-w-0 max-w-xl flex-1"><KeyValueTable bind:rows={authParams} namePlaceholder="prompt" valuePlaceholder="login" onchange={() => set('authorize_params', toObj(authParams))} /></div>
			</div>
		{/if}
		<div class="flex items-start gap-3">
			{@render row('Token parameters')}
			<div class="min-w-0 max-w-xl flex-1"><KeyValueTable bind:rows={tokenParams} onchange={() => set('token_params', toObj(tokenParams))} /></div>
		</div>
		<div class="flex items-start gap-3">
			{@render row('Send token')}
			<div class="flex flex-wrap items-center gap-2">
				<select class="k-field !w-auto !border-line !bg-input !font-sans" value={str('token_use') || 'access_token'} onchange={(e) => set('token_use', (e.currentTarget as HTMLSelectElement).value === 'access_token' ? undefined : 'id_token')}>
					<option value="access_token">Access token</option>
					<option value="id_token">ID token</option>
				</select>
				<span class="text-fg-subtle">as</span>
				<select class="k-field !w-auto !border-line !bg-input !font-sans" value={str('token_placement') || 'header'} onchange={(e) => set('token_placement', (e.currentTarget as HTMLSelectElement).value === 'header' ? undefined : (e.currentTarget as HTMLSelectElement).value)}>
					<option value="header">Header</option>
					<option value="query">Query parameter</option>
					<option value="body">Body field</option>
				</select>
				<input class="k-field mono !w-36 !border-line !bg-input" placeholder={str('token_placement') === 'header' || !str('token_placement') ? 'Authorization' : 'access_token'} value={str('token_name')} oninput={(e) => set('token_name', (e.currentTarget as HTMLInputElement).value)} />
				{#if !str('token_placement') || str('token_placement') === 'header'}
					<input class="k-field mono !w-24 !border-line !bg-input" placeholder="Bearer" value={str('token_prefix')} oninput={(e) => set('token_prefix', (e.currentTarget as HTMLInputElement).value)} />
				{/if}
			</div>
		</div>
		{@render field('name', 'Share as', 'default', false, `Other requests can use {{oauth.${str('name') || 'default'}.access_token}}`)}
		<div class="flex items-center gap-3">
			{@render row('Auto refresh')}
			<Switch checked={cfg.auto_refresh !== false} onchange={(v) => set('auto_refresh', v ? undefined : false)} aria-label="Auto refresh" />
		</div>
		<div class="flex items-center gap-3">
			{@render row('Verify TLS')}
			<Switch checked={cfg.verify_tls !== false} onchange={(v) => set('verify_tls', v ? undefined : false)} aria-label="Verify TLS" />
		</div>
	{/if}

	<!-- Token status and actions -->
	<div class="mt-2 rounded border border-line">
		<div class="flex flex-wrap items-center gap-2 border-b border-line px-3 py-2">
			<span class="k-label mr-1">Token</span>
			{#if status?.token}
				<span class="text-[12px] {expiresIn !== null && expiresIn < 30 ? 'text-delete' : 'text-ok'}">
					{expiresIn === null ? 'no expiry' : expiresIn > 0 ? `valid, expires in ${expiresIn < 120 ? expiresIn + ' s' : Math.round(expiresIn / 60) + ' min'}` : 'expired'}
				</span>
				{#if status.token.refresh_token}<span class="text-[12px] text-fg-subtle">· refresh token stored</span>{/if}
				<span class="text-[12px] text-fg-subtle">· {ws.env(colId) ? `environment ${ws.env(colId)}` : 'no environment'}</span>
			{:else}
				<span class="text-[12px] text-fg-subtle">none stored for this environment</span>
			{/if}
			<span class="flex-1"></span>
			{#if busy}
				<span class="text-[12px] text-fg-muted">{busy === 'login' ? 'Logging in…' : busy === 'discovery' ? 'Discovering…' : 'Working…'}</span>
				<button class="rounded border border-line px-3 py-1 text-[12px] font-bold text-strong hover:border-delete hover:text-delete" onclick={cancel}>Cancel</button>
			{:else}
				<button class="rounded bg-accent px-3 py-1 text-[12px] font-bold text-accent-fg hover:bg-accent-hover" onclick={() => run('login')}>
					{status?.token ? 'Log in again' : grant === 'client_credentials' ? 'Get token' : 'Log in'}
				</button>
			{/if}
			<button class="rounded border border-line px-2.5 py-1 text-[12px] hover:border-border-strong disabled:opacity-40" disabled={!!busy} onclick={() => run('test')}>Test connection</button>
		</div>
		{#if status?.token}
			<div class="flex flex-wrap gap-1.5 border-b border-line px-3 py-2">
				{#each [['refresh', 'Refresh'], ['userinfo', 'UserInfo'], ['introspect', 'Introspect'], ['revoke', 'Revoke'], ['logout', 'Forget token']] as [what, label]}
					<button class="rounded px-2 py-0.5 text-[12px] text-fg-muted hover:bg-hover hover:text-fg disabled:opacity-40" disabled={!!busy} onclick={() => run(what as Parameters<typeof oauthApi.run>[1])}>{label}</button>
				{/each}
				{#if status.logout_url}
					<button class="rounded px-2 py-0.5 text-[12px] text-fg-muted hover:bg-hover hover:text-fg" onclick={() => openUrl(status!.logout_url!)}>Log out at provider</button>
				{/if}
			</div>
			<div class="flex flex-col gap-2 p-3">
				<TokenInspector name="access_token" token={status.token.access_token} skew={status.token.skew ?? null} scopes={scopes} audience={str('audience') || undefined} />
				{#if status.token.id_token}<TokenInspector name="id_token" token={status.token.id_token} skew={status.token.skew ?? null} />{/if}
			</div>
		{/if}

		{#if device}
			<div class="border-b border-line bg-input px-4 py-4 text-center">
				<p class="text-fg-muted">Open <button class="text-accent hover:underline" onclick={() => openUrl(device!.complete ?? device!.uri)}>{device.uri}</button> and enter</p>
				<p class="mono mt-2 text-[28px] font-bold tracking-[0.2em] text-strong">{device.code}</p>
				<p class="mt-1 text-[12px] text-fg-subtle">knock is waiting in the background.</p>
			</div>
		{/if}
		{#if awaiting && mode !== 'loopback'}
			<div class="flex flex-col gap-2 border-b border-line bg-input px-3 py-3">
				<span class="text-[12px] text-fg">{mode === 'manual' ? 'Paste the URL of the page you landed on, or just the code:' : 'Waiting for the knock:// link. If the browser does not hand it over, paste the URL here:'}</span>
				<div class="flex gap-2">
					<input class="k-field mono flex-1 !border-line !bg-panel" bind:value={pasted} placeholder="https://…?code=…&state=…" onkeydown={(e) => e.key === 'Enter' && sendPasted()} />
					<button class="rounded bg-accent px-3 text-[12px] font-bold text-accent-fg hover:bg-accent-hover" onclick={sendPasted}>Continue</button>
					<button class="px-2 text-[12px] text-fg-muted hover:text-fg" onclick={cancel}>Cancel</button>
				</div>
			</div>
		{/if}

		{#if busy && live.length}
			<div class="max-h-96 overflow-auto"><AuthDebugView debug={asDebug(live, [])} /></div>
		{:else if lastRun && !shownFlow}
			<div class="max-h-[32rem] overflow-auto"><AuthDebugView debug={asDebug(lastRun.steps, lastRun.warnings)} /></div>
		{/if}
	</div>

	{#if status?.flows.length}
		<div>
			<div class="k-label mb-1.5">Last flows <span class="font-normal normal-case tracking-normal text-fg-subtle">(stored with secrets masked)</span></div>
			{#each status.flows as fl (fl.id)}
				<button class="flex w-full items-center gap-3 border-b border-line/60 py-1.5 text-left text-[12px] hover:bg-hover/40 {shownFlow?.id === fl.id ? 'bg-hover/50' : ''}" onclick={() => (shownFlow = shownFlow?.id === fl.id ? null : fl)}>
					<Icon name={fl.ok ? 'check' : 'x'} size={12} class={fl.ok ? 'text-ok' : 'text-delete'} />
					<span class="w-40 text-fg">{fl.kind.replace(/_/g, ' ')}</span>
					<span class="min-w-0 flex-1 truncate text-fg-muted">{fl.steps.find((s) => s.status === 'error')?.summary ?? fl.steps.at(-1)?.summary ?? ''}</span>
					<span class="text-fg-subtle"><RelativeTime date={fl.at} format="short" /></span>
				</button>
				{#if shownFlow?.id === fl.id}
					<div class="max-h-[32rem] overflow-auto border-b border-line"><AuthDebugView debug={asDebug(fl.steps, fl.warnings)} /></div>
				{/if}
			{/each}
		</div>
	{/if}
</div>

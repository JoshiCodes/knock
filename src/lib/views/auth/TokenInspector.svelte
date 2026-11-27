<script lang="ts">
	import { toast } from '@joshicodes/cock';
	import { ws } from '$lib/state/workspace.svelte';

	interface Props {
		name: string;
		token: string;
		/** Expected audience and scopes, for warnings. */
		audience?: string;
		scopes?: string[];
		/** Server clock skew in seconds (server minus local), from the Date header. */
		skew?: number | null;
		signature?: string | null;
	}
	let { name, token, audience, scopes, skew = null, signature = null }: Props = $props();

	const CLAIMS: Record<string, string> = {
		iss: 'Issuer: who created the token',
		sub: 'Subject: who the token is about',
		aud: 'Audience: which API may accept it',
		exp: 'Expires at',
		iat: 'Issued at',
		nbf: 'Not valid before',
		jti: 'Unique token id',
		scope: 'Granted scopes',
		scp: 'Granted scopes',
		azp: 'Authorized party: the client the token was issued to',
		nonce: 'Value from the login request, ties the ID token to it',
		auth_time: 'When the user authenticated',
		acr: 'Authentication context class',
		amr: 'Authentication methods used',
		sid: 'Session id',
		client_id: 'Client the token was issued to',
		typ: 'Token type',
		alg: 'Signature algorithm',
		kid: 'Key id, used to find the signing key in the JWKS'
	};

	function b64url(s: string): string {
		const pad = s.replace(/-/g, '+').replace(/_/g, '/');
		const bin = atob(pad + '==='.slice((pad.length + 3) % 4));
		return new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)));
	}

	let decoded = $derived.by(() => {
		const parts = token.split('.');
		if (parts.length !== 3) return null;
		try {
			return { header: JSON.parse(b64url(parts[0])), payload: JSON.parse(b64url(parts[1])) } as {
				header: Record<string, unknown>;
				payload: Record<string, unknown>;
			};
		} catch {
			return null;
		}
	});

	let now = $state(Date.now() / 1000);
	$effect(() => {
		const t = setInterval(() => (now = Date.now() / 1000), 1000);
		return () => clearInterval(t);
	});

	let warnings = $derived.by(() => {
		const w: string[] = [];
		const p = decoded?.payload;
		if (!p) return w;
		if (typeof p.exp === 'number' && p.exp < now) w.push('Expired');
		if (typeof p.nbf === 'number' && p.nbf > now + 30) w.push('Not valid yet (nbf is in the future)');
		if (audience) {
			const aud = Array.isArray(p.aud) ? p.aud : [p.aud];
			if (!aud.includes(audience)) w.push(`aud does not contain "${audience}"`);
		}
		if (scopes?.length) {
			const granted = String(p.scope ?? p.scp ?? '').split(/[\s,]+/);
			const missing = scopes.filter((s) => !granted.includes(s));
			if (missing.length && (p.scope || p.scp)) w.push(`Scope missing: ${missing.join(', ')}`);
		}
		return w;
	});

	function timeValue(k: string, v: unknown): boolean {
		return ['exp', 'iat', 'nbf', 'auth_time', 'updated_at'].includes(k) && typeof v === 'number';
	}

	function countdown(sec: number): string {
		const d = Math.round(sec - now);
		const abs = Math.abs(d);
		const s = abs < 120 ? `${abs} s` : abs < 7200 ? `${Math.round(abs / 60)} min` : abs < 172800 ? `${Math.round(abs / 3600)} h` : `${Math.round(abs / 86400)} days`;
		return d >= 0 ? `in ${s}` : `${s} ago`;
	}

	const shown = (v: string) => (ws.maskSecrets ? '••••••' : v);
</script>

<div class="rounded border border-line">
	<div class="flex items-center gap-2 border-b border-line px-2 py-1">
		<span class="k-label">{name.replace(/_/g, ' ')}</span>
		<span class="text-[11px] text-fg-subtle">{decoded ? `JWT · ${decoded.header.alg ?? '?'}` : 'opaque token'}</span>
		{#if signature}<span class="text-[11px] {signature === 'valid' ? 'text-ok' : 'text-delete'}">signature {signature}</span>{/if}
		<span class="flex-1"></span>
		<button
			class="text-[11px] text-accent hover:underline"
			onclick={() => {
				navigator.clipboard.writeText(token);
				toast.success('Token copied');
			}}>copy</button
		>
	</div>
	{#each warnings as w}
		<div class="border-b border-line bg-delete/8 px-2 py-1 text-[12px] text-delete">{w}</div>
	{/each}
	{#if !decoded}
		<div class="mono break-all px-2 py-1.5 text-[11.5px] text-fg-muted">{shown(token)}</div>
		<p class="px-2 pb-2 text-[11.5px] text-fg-subtle">Not a JWT, so knock cannot read it. Token introspection (RFC 7662) asks the server what it means.</p>
	{:else}
		{#each [['header', decoded.header], ['payload', decoded.payload]] as [label, obj]}
			<div class="k-label px-2 pt-2">{label}</div>
			{#each Object.entries(obj as Record<string, unknown>) as [k, v]}
				<div class="mono flex items-start gap-3 px-2 py-0.5 text-[12px]">
					<span class="w-28 shrink-0 text-get" title={CLAIMS[k] ?? ''}>{k}</span>
					<span class="min-w-0 flex-1 break-all">
						{#if timeValue(k, v)}
							{new Date((v as number) * 1000).toLocaleString()}
							<span class="font-sans text-fg-muted">({countdown(v as number)})</span>
						{:else}
							{typeof v === 'string' ? v : JSON.stringify(v)}
						{/if}
					</span>
					{#if CLAIMS[k]}<span class="hidden shrink-0 font-sans text-[11px] text-fg-subtle xl:inline">{CLAIMS[k]}</span>{/if}
				</div>
			{/each}
		{/each}
		{#if skew !== null && Math.abs(skew) > 5}
			<p class="px-2 pb-2 pt-1 text-[11.5px] text-post">Your clock is {Math.abs(Math.round(skew))} s {skew > 0 ? 'behind' : 'ahead of'} the server (Date header). Expiry checks can be off by that much.</p>
		{/if}
		<div class="h-1.5"></div>
	{/if}
</div>

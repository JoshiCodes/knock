import type { KeyValue, Request, RequestSettings } from './types';

export const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'];

export const DEFAULT_SETTINGS: RequestSettings = {
	timeout_ms: 30000,
	follow_redirects: true,
	max_redirects: 10,
	verify_tls: true,
	http_version: 'auto',
	cookies: true,
	retry_on_401: true
};

export function newRequest(kind: Request['type'] = 'http'): Request {
	const base: Request = {
		name: kind === 'ws' ? 'New WebSocket' : kind === 'graphql' ? 'New GraphQL query' : 'New request',
		type: kind,
		method: kind === 'graphql' ? 'POST' : 'GET',
		url: '',
		auth: 'inherit'
	};
	if (kind === 'graphql') base.graphql = { query: 'query {\n  \n}\n', variables: '' };
	if (kind === 'ws') base.ws = { subprotocols: [], messages: [] };
	return normalizeRequest(base);
}

/** Fills optional parts so editors can bind to them directly. */
export function normalizeRequest(r: Request): Request {
	r.params ??= { query: [], path: {} };
	r.params.query ??= [];
	r.params.path ??= {};
	r.headers ??= [];
	r.body ??= { type: 'none' };
	r.body.form ??= [];
	r.body.multipart ??= [];
	r.body.content ??= '';
	r.vars ??= {};
	r.extract ??= [];
	r.assert ??= [];
	r.settings = { ...DEFAULT_SETTINGS, ...(r.settings ?? {}) };
	r.auth ??= 'inherit';
	if (r.type === 'graphql') r.graphql ??= { query: '', variables: '' };
	if (r.type === 'ws') r.ws ??= { subprotocols: [], messages: [] };
	if (!r.method) r.method = 'GET';
	return r;
}

/** Splits `?a=1&b` off a URL into rows, keeping `{{vars}}` intact. */
export function parseQuery(url: string): KeyValue[] {
	const q = url.indexOf('?');
	if (q < 0) return [];
	let qs = url.slice(q + 1);
	const hash = qs.indexOf('#');
	if (hash >= 0) qs = qs.slice(0, hash);
	if (!qs) return [];
	return qs.split('&').map((pair) => {
		const eq = pair.indexOf('=');
		const name = eq < 0 ? pair : pair.slice(0, eq);
		const value = eq < 0 ? '' : pair.slice(eq + 1);
		return { name: safeDecode(name), value: safeDecode(value) };
	});
}

function safeDecode(s: string): string {
	try {
		return decodeURIComponent(s.replace(/\+/g, ' '));
	} catch {
		return s;
	}
}

function encodePart(s: string): string {
	// Keep variables readable in the URL bar.
	return s
		.split(/(\{\{.*?\}\})/g)
		.map((p) => (p.startsWith('{{') ? p : encodeURIComponent(p).replace(/%2F/gi, '/').replace(/%3A/gi, ':').replace(/%2C/gi, ',')))
		.join('');
}

/** Rewrites the query of `url` from the enabled rows. Disabled rows stay in the table only. */
export function withQuery(url: string, rows: KeyValue[]): string {
	const hashAt = url.indexOf('#');
	const hash = hashAt >= 0 ? url.slice(hashAt) : '';
	const noHash = hashAt >= 0 ? url.slice(0, hashAt) : url;
	const q = noHash.indexOf('?');
	const base = q >= 0 ? noHash.slice(0, q) : noHash;
	const enabled = rows.filter((r) => r.enabled !== false && (r.name || r.value));
	if (!enabled.length) return base + hash;
	const qs = enabled
		.map((r) => (r.value === '' && !r.name.includes('=') ? encodePart(r.name) : `${encodePart(r.name)}=${encodePart(r.value)}`))
		.join('&');
	return `${base}?${qs}${hash}`;
}

/** Merges rows parsed from the URL with the table, keeping disabled rows and descriptions. */
export function mergeQuery(fromUrl: KeyValue[], table: KeyValue[]): KeyValue[] {
	const out: KeyValue[] = [];
	const used = new Set<number>();
	let urlIdx = 0;
	for (const row of table) {
		if (row.enabled === false) {
			out.push(row);
			continue;
		}
		const next = fromUrl[urlIdx++];
		if (!next) continue;
		out.push({ ...row, name: next.name, value: next.value });
		used.add(urlIdx - 1);
	}
	for (let i = urlIdx; i < fromUrl.length; i++) out.push({ ...fromUrl[i] });
	return out;
}

export function pathParamNames(url: string): string[] {
	const m = url.match(/^[a-z]+:\/\/[^/]*/i);
	let path = m ? url.slice(m[0].length) : url.replace(/^\{\{[^}]+\}\}/, '');
	path = path.split(/[?#]/)[0];
	return path
		.split('/')
		.filter((s) => s.startsWith(':') && /^:[\w-]+$/.test(s))
		.map((s) => s.slice(1));
}

export function methodColor(m: string | undefined): string {
	switch ((m ?? 'GET').toUpperCase()) {
		case 'GET':
			return 'text-get';
		case 'POST':
			return 'text-post';
		case 'PUT':
			return 'text-put';
		case 'PATCH':
			return 'text-patch';
		case 'DELETE':
			return 'text-delete';
		default:
			return 'text-soft';
	}
}

export function statusColor(s: number | undefined | null): string {
	if (!s) return 'text-delete';
	if (s < 300) return 'text-ok';
	if (s < 400) return 'text-post';
	return 'text-delete';
}

export function formatBytes(n: number | null | undefined): string {
	if (n == null) return '';
	if (n < 1024) return `${n} B`;
	if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
	return `${(n / 1024 / 1024).toFixed(2)} MB`;
}

export function formatMs(n: number | null | undefined): string {
	if (n == null) return '';
	if (n < 1000) return `${Math.round(n)} ms`;
	return `${(n / 1000).toFixed(2)} s`;
}

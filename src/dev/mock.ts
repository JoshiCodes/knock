// Dev only: a stand-in for the Tauri bridge so the UI runs in a plain browser
// (`npm run dev`, then open http://localhost:1420/?mock). Used for screenshots
// and design work; never part of a build.

const json = (v: unknown) => JSON.parse(JSON.stringify(v));

const tree = {
	id: '',
	name: 'Sigil',
	children: [
		{
			node: 'folder',
			id: 'openid-discovery',
			name: 'OpenID Discovery',
			children: [
				{ node: 'request', id: 'openid-discovery/openid-configuration.yaml', name: 'OpenID Configuration', type: 'http', method: 'GET' },
				{ node: 'request', id: 'openid-discovery/openid-jwks.yaml', name: 'OpenID JWKs', type: 'http', method: 'GET' }
			]
		},
		{
			node: 'folder',
			id: 'auth',
			name: 'Auth',
			children: [
				{ node: 'request', id: 'auth/login.yaml', name: 'Login', type: 'http', method: 'POST' },
				{ node: 'request', id: 'auth/user-info.yaml', name: 'User Info', type: 'http', method: 'GET' }
			]
		},
		{ node: 'folder', id: 'users', name: 'Users', children: [
			{ node: 'request', id: 'users/create-user.yaml', name: 'Create user', type: 'http', method: 'POST' },
			{ node: 'request', id: 'users/update-user.yaml', name: 'Update user', type: 'http', method: 'PATCH' },
			{ node: 'request', id: 'users/delete-user.yaml', name: 'Delete user', type: 'http', method: 'DELETE' },
			{ node: 'request', id: 'users/search.gql.yaml', name: 'Search', type: 'graphql', method: 'POST' }
		] },
		{ node: 'request', id: 'events.ws.yaml', name: 'Events', type: 'ws', method: 'GET' }
	]
};

const collection = {
	id: 'demo',
	root: '/home/you/projects/sigil/knock',
	name: 'Sigil',
	tree,
	environments: [
		{ id: 'local', name: 'local', color: '#2EC4F1', protected: false },
		{ id: 'prod', name: 'Production', color: '#FF5C5C', protected: true }
	],
	problems: []
};

const requests: Record<string, unknown> = {
	'auth/login.yaml': {
		name: 'Login',
		type: 'http',
		method: 'POST',
		url: '{{BASE}}/api/login?remember=true',
		params: { query: [{ name: 'remember', value: 'true' }], path: {} },
		headers: [
			{ name: 'Origin', value: '{{BASE}}' },
			{ name: 'Accept', value: 'application/json' }
		],
		auth: 'inherit',
		body: {
			type: 'json',
			content:
				'{\n  "username": "alice",\n  "password": "{{secret.password}}",\n  "remember": true,\n  "device": {\n    "id": "{{$uuid}}",\n    "name": "knock on CachyOS",\n    "trusted": false\n  },\n  "scopes": ["openid", "profile"],\n  "maxAge": {{sessionMinutes}}\n}'
		},
		extract: [{ var: 'token', from: 'json', path: '$.access_token' }],
		assert: [
			{ on: 'status', equals: 200 },
			{ on: 'json', path: '$.user.id', exists: true },
			{ on: 'time', lt: 500 }
		],
		scripts: {
			pre: 'knock.vars.set("tenant", "acme");\nconsole.log("tenant", knock.vars.get("tenant"));\n',
			post: 'const body = knock.response.json();\nknock.test("user has roles", () => knock.assert(body.user.roles.length > 0));\nknock.test("session needs MFA", () => knock.assert(body.session.mfa, "mfa should be on for admins"));\n'
		}
	}
};

const response = {
	output: {
		request: {
			method: 'POST',
			url: 'http://localhost:5173/api/login?remember=true',
			headers: [
				['Origin', 'http://localhost:5173'],
				['Content-Type', 'application/json']
			],
			body: '{}'
		},
		response: {
			status: 200,
			status_text: 'OK',
			http_version: '1.1',
			url: 'http://localhost:5173/api/login?remember=true',
			headers: [
				['content-type', 'application/json; charset=utf-8'],
				['set-cookie', 'sigil_session=7a2…; Path=/; HttpOnly; SameSite=Lax'],
				['x-request-id', '01JDX4Z8T9K3']
			],
			cookies: [{ name: 'sigil_session', value: '7a2LqAoHcJz2', domain: 'localhost', path: '/', expires: null, secure: false, http_only: true, same_site: 'Lax' }],
			size: 734,
			header_size: 212,
			content_type: 'application/json',
			timings: { ttfb_ms: 38.2, download_ms: 1.4, total_ms: 41.7, redirect_ms: 0 },
			redirects: [],
			remote_addr: '127.0.0.1:5173',
			body_file: null
		},
		auth: { kind: 'none', origin: null, source: null, steps: [], sent: [], warnings: [], flow_id: null },
		asserts: [
			{ index: 0, label: 'status equals', passed: true, expected: '200', actual: '200' },
			{ index: 1, label: 'json $.user.id exists', passed: true, expected: 'true', actual: '"u_8f2"' },
			{ index: 2, label: 'response time (ms) <', passed: true, expected: '500', actual: '42' },
			{ index: 0, label: 'user has roles', passed: true, expected: '', actual: '', script: true },
			{ index: 0, label: 'session needs MFA', passed: false, expected: '', actual: 'mfa should be on for admins', script: true }
		],
		extracted: [{ var: 'token', value: 'eyJhbGciOi…', persist: false, error: null }],
		error: null,
		missing: [],
		retried: false,
		logs: [
			{ phase: 'pre', level: 'log', message: 'tenant acme' },
			{ phase: 'post', level: 'warn', message: 'token expires in 900 s' }
		]
	},
	body_id: 'b1',
	history_id: 1,
	body_file: null
};

const responseBody = JSON.stringify(
	{
		access_token: 'eyJhbGciOiJSUzI1NiIsImtpZCI6ImsxIn0.eyJzdWIiOiJ1XzhmMiJ9.c2ln',
		token_type: 'Bearer',
		expires_in: 900,
		user: { id: 'u_8f2', name: 'Alice Liddell', email: 'alice@example.com', roles: ['admin', 'editor'], createdAt: '2026-03-14T09:26:53Z', quota: 12345678901234567890 },
		session: { id: 's_19c', idleTimeout: 1800, mfa: false }
	},
	null,
	2
);

const vars = [
	{ name: 'BASE', value: 'http://localhost:5173', scope: 'environment', source: 'local', secret: false, problem: null },
	{ name: 'sessionMinutes', value: '480', scope: 'collection', source: 'knock.yaml', secret: false, problem: null },
	{ name: 'token', value: 'eyJhbGciOi…', scope: 'runtime', source: 'runtime', secret: false, problem: null }
];

const historyEntries = [
	{ id: 3, at: new Date(Date.now() - 60_000).toISOString(), collection: 'demo', request_id: 'auth/login.yaml', name: 'Login', method: 'POST', url: 'http://localhost:5173/api/login', status: 200, duration_ms: 41.7, size: 734, error: null, has_body: true },
	{ id: 2, at: new Date(Date.now() - 600_000).toISOString(), collection: 'demo', request_id: null, name: 'User Info', method: 'GET', url: 'http://localhost:8080/oauth2/userinfo', status: 401, duration_ms: 12, size: 64, error: null, has_body: true },
	{ id: 1, at: new Date(Date.now() - 3_600_000).toISOString(), collection: 'demo', request_id: null, name: 'Delete user', method: 'DELETE', url: 'http://localhost:5173/api/users/7', status: 204, duration_ms: 18, size: 0, error: null, has_body: false }
];

// What the snapshot would give back: the URL as written, secrets left out.
function historySnapshot(h: (typeof historyEntries)[number]) {
	const stored = h.request_id ? requests[h.request_id] : null;
	if (stored) return json(stored);
	return { name: h.name, type: 'http', method: h.method, url: h.url.replace('http://localhost:5173', '{{BASE}}'), auth: 'inherit' };
}

type MockNode = { node: string; id: string; name: string; children?: MockNode[]; type?: string; method?: string };
function findFolder(nodes: MockNode[], id: string): MockNode | undefined {
	for (const n of nodes) {
		if (n.node !== 'folder') continue;
		if (n.id === id) return n;
		const f = findFolder(n.children ?? [], id);
		if (f) return f;
	}
}


// OpenAPI: the demo collection was made from a spec; an update brings 2.4.0.
const specs: Record<string, { source: string; version: string | null; title: string | null }> = {
	demo: { source: 'openapi.yaml', version: '2.3.0', title: 'Sigil API' }
};
const op = (method: string, path: string, name: string, folder: string, id: string | null, changes: string[] = []) => ({ id, name, method, path, folder, changes });
function openapiPlan(col: string, source: string | null) {
	const spec = specs[col];
	const src = source ?? spec?.source;
	if (!src) throw 'no spec linked to this collection yet';
	if (/fail|nope/.test(src)) throw `${src}: could not fetch the spec (connection refused)`;
	if (spec?.version === '2.4.0' && src === spec.source) {
		return { source: src, from_version: '2.4.0', to_version: '2.4.0', added: [], updated: [], removed: [], unchanged: 14, environments: [], warnings: [] };
	}
	return {
		source: src,
		from_version: spec?.version ?? null,
		to_version: '2.4.0',
		added: [
			op('POST', '/api/users/{id}/roles', 'Grant role', 'Users', null),
			op('DELETE', '/api/users/{id}/roles/{role}', 'Revoke role', 'Users', null),
			op('GET', '/api/audit', 'Audit log', 'Audit', null)
		],
		updated: [
			op('GET', '/api/users', 'Search', 'Users', 'users/search.gql.yaml', ['query parameter `sort` added', 'query parameter `limit` now required']),
			op('POST', '/api/login', 'Login', 'Auth', 'auth/login.yaml', ['body schema changed', 'docs updated']),
			op('PATCH', '/api/users/{id}', 'Update user', 'Users', 'users/update-user.yaml', ['header `If-Match` added'])
		],
		removed: [op('GET', '/oauth2/userinfo', 'User Info', 'Auth', 'auth/user-info.yaml')],
		unchanged: 8,
		environments: ['new environment `staging`', 'local: variable `region` added'],
		warnings: ['`/api/export` uses a multipart body with a binary part; the request gets a placeholder file']
	};
}

const imported: Record<string, typeof collection> = {};
function mockImport(args: Record<string, unknown>, text?: string) {
	const source = String(args.source ?? '');
	if (/fail|nope/.test(source)) throw `${source}: could not fetch the spec (connection refused)`;
	const dest = String(args.dest).replace(/\/+$/, '');
	const isSpec = /openapi|swagger|api-docs|\.ya?ml$/i.test(source) || /^\s*(openapi|swagger)/.test(text ?? '');
	const name = (args.name as string) || (isSpec ? 'Petstore' : dest.split('/').pop() || 'Imported');
	const id = `imp-${Object.keys(imported).length + 1}`;
	const req = (folder: string, n: string, method: string) => ({ node: 'request', id: `${folder}/${n.toLowerCase().replace(/\s+/g, '-')}.yaml`, name: n, type: 'http', method });
	const c = {
		id,
		root: dest,
		name,
		tree: {
			id: '',
			name,
			children: [
				{ node: 'folder', id: 'pets', name: 'Pets', children: [req('pets', 'List pets', 'GET'), req('pets', 'Create pet', 'POST'), req('pets', 'Get pet', 'GET'), req('pets', 'Delete pet', 'DELETE')] },
				{ node: 'folder', id: 'store', name: 'Store', children: [req('store', 'Inventory', 'GET'), req('store', 'Place order', 'POST')] }
			]
		},
		environments: [
			{ id: 'local', name: 'local', color: '#2EC4F1', protected: false },
			{ id: 'production', name: 'production', color: '#FF5C5C', protected: true }
		],
		problems: []
	} as unknown as typeof collection;
	imported[id] = c;
	if (isSpec) specs[id] = { source: source || 'pasted', version: '1.0.0', title: name };
	const warnings = isSpec ? ['`/pets/{id}/photo` takes a binary body; the request gets a placeholder file', 'security scheme `api_key` in a cookie is not supported; set the cookie by hand'] : [];
	if (args.baseUrl) warnings.length = 0;
	return [{ collection_root: dest, requests: 6, folders: 2, environments: ['local', 'production'], scripts_skipped: isSpec ? 0 : 3, warnings }, json(c)];
}

function handle(cmd: string, args: Record<string, unknown>): unknown {
	switch (cmd) {
		case 'collection_open':
		case 'collection_get':
			return json(imported[args.id as string] ?? collection);
		case 'import_detect': {
			const t = String(args.text).trim();
			if (/^curl\s/i.test(t)) return 'curl';
			if (/^(\{\s*")?(openapi|swagger)/.test(t)) return 'openapi';
			if (t.includes('"_postman_id"') || t.includes('getpostman.com')) return 'postman-collection';
			if (t.includes('"_type"') && t.includes('"export"')) return 'insomnia';
			return null;
		}
		case 'import_source':
			return new Promise((r, x) => setTimeout(() => { try { r(mockImport(args)); } catch (e) { x(e); } }, 400));
		case 'import_text':
			return mockImport(args, String(args.text));
		case 'openapi_info':
			return json(specs[args.col as string] ?? { source: null, version: null, title: null });
		case 'openapi_plan':
			return new Promise((r, x) => setTimeout(() => { try { r(openapiPlan(args.col as string, args.source as string | null)); } catch (e) { x(e); } }, 300));
		case 'openapi_apply': {
			const plan = openapiPlan(args.col as string, args.source as string | null);
			specs[args.col as string] = { source: plan.source, version: plan.to_version, title: specs[args.col as string]?.title ?? null };
			if (args.col === 'demo') {
				const users = findFolder(tree.children, 'users')!;
				for (const a of plan.added.filter((a) => a.folder === 'Users')) {
					users.children!.push({ node: 'request', id: `users/${a.name.toLowerCase().replace(/\s+/g, '-')}.yaml`, name: a.name, type: 'http', method: a.method });
				}
				if (args.deleteRemoved) {
					const auth = findFolder(tree.children, 'auth')!;
					auth.children = auth.children!.filter((n) => n.id !== 'auth/user-info.yaml');
				}
				return [plan, json(collection)];
			}
			return [plan, json(imported[args.col as string] ?? collection)];
		}
		case 'recent_collections':
			return ['/home/you/projects/sigil/knock', '/home/you/work/billing-api/knock'];
		case 'request_get':
			return json(
				requests[args.id as string] ?? {
					name: String(args.id).split('/').pop()?.replace(/\.(gql|ws)?\.?yaml$/, ''),
					type: 'http',
					method: 'GET',
					url: '{{BASE}}/api/' + String(args.id).replace(/\.yaml$/, ''),
					auth: 'inherit'
				}
			);
		case 'vars_list':
			return { vars, dynamic: [['$uuid', 'Random UUID v4'], ['$timestamp', 'Unix time in seconds']] };
		case 'request_send':
			return new Promise((r) => setTimeout(() => r(json(response)), 350));
		case 'response_body':
			return new TextEncoder().encode(responseBody).buffer;
		case 'request_preview':
			return { request: response.output.request, auth: response.output.auth, missing: [], error: null };
		case 'history_list':
			return historyEntries;
		case 'history_get': {
			const h = historyEntries.find((x) => x.id === args.id)!;
			return { request: historySnapshot(h), response: h.id === 3 ? response.output.response : null, body_id: h.has_body ? 'b1' : null };
		}
		case 'history_save': {
			// Same shape as the backend: a new file in the folder, named after the request.
			const h = historyEntries.find((x) => x.id === args.id)!;
			const name = String(args.name);
			const folder = String(args.folder);
			const siblings = folder ? (findFolder(tree.children, folder)?.children ?? tree.children) : tree.children;
			const base = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'untitled';
			let file = `${base}.yaml`;
			for (let n = 2; siblings.some((x) => x.id === (folder ? `${folder}/${file}` : file)); n++) file = `${base}-${n}.yaml`;
			const id = folder ? `${folder}/${file}` : file;
			requests[id] = { ...historySnapshot(h), name };
			siblings.push({ node: 'request', id, name, type: 'http', method: h.method });
			return { id, collection: json(collection) };
		}
		case 'env_get':
			return { name: args.id === 'prod' ? 'Production' : 'local', vars: { BASE: 'http://localhost:5173', clientId: 'knock', clientSecret: { secret: true } } };
		case 'env_secrets':
			return [{ name: 'clientSecret', source: 'keyring', value: '••••' }];
		case 'manifest_get':
			return { version: 1, name: 'Sigil', id: 'demo', auth: { type: 'oauth2', issuer: '{{BASE}}/realms/default', client_id: 'test', client_secret: '{{secret.clientSecret}}', scopes: 'openid profile email' }, headers: [], vars: { sessionMinutes: '480' } };
		case 'oauth_status':
			return { key: 'oauth:demo', redirect_uri: 'http://127.0.0.1:53127/callback', token: null, flows: [], logout_url: null };
		case 'inherited_headers':
			return [
				{ name: 'User-Agent', value: 'knock-tests/1.0', enabled: true, source: '', source_name: 'Sigil' },
				{ name: 'Accept', value: '*/*', enabled: true, source: '', source_name: 'Sigil' },
				{ name: 'X-Team', value: 'identity', enabled: true, source: 'auth', source_name: 'Auth' }
			];
		case 'app_version':
			return '0.1.0';
		case 'globals_get':
			return {};
		case 'runtime_list':
			return { token: 'eyJhbGciOi…' };
		case 'cookies_list':
			return response.output.response.cookies;
		case 'setting_get':
			return null;
		case 'path_params':
			return [];
		case 'plugin:window|is_maximized':
			return false;
		default:
			if (cmd.startsWith('plugin:event|')) return 0;
			if (cmd.startsWith('plugin:')) return null;
			return null;
	}
}

let cb = 0;
const w = window as unknown as Record<string, unknown>;
w.__TAURI_INTERNALS__ = {
	metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } },
	transformCallback: () => ++cb,
	unregisterCallback: () => {},
	convertFileSrc: (p: string) => p,
	invoke: async (cmd: string, args: Record<string, unknown> = {}) => handle(cmd, args)
};
w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };

try {
	if (!localStorage.getItem('knock.open')) {
		localStorage.setItem('knock.open', JSON.stringify([collection.root]));
		localStorage.setItem('knock.tabs', JSON.stringify([{ kind: 'request', col: 'demo', id: 'auth/login.yaml' }]));
		localStorage.setItem('knock.expanded', JSON.stringify(['demo:auth', 'demo:users']));
	}
} catch {
	/* storage blocked */
}
export {};

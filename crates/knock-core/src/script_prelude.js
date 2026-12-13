// Sets up `knock` and `console` for one script run. Evaluates to a function
// that takes the input and returns a function collecting the results as JSON.
(function (inputJson, body, envGet) {
	'use strict';
	const input = JSON.parse(inputJson);
	const tests = [];
	const logs = [];
	const vars = new Map();

	const show = (v) => {
		if (typeof v === 'string') return v;
		if (v instanceof Error) return String(v);
		if (v === undefined || typeof v === 'function' || typeof v === 'symbol') return String(v);
		try {
			const s = JSON.stringify(v);
			return s === undefined ? String(v) : s;
		} catch (e) {
			return String(v);
		}
	};
	const failure = (e) => {
		if (!(e instanceof Error)) return show(e);
		return e.name === 'Error' || !e.message ? e.message || e.name : e.name + ': ' + e.message;
	};
	const logger = (level) => (...args) => {
		if (logs.length < 1000) logs.push({ level, message: args.map(show).join(' ').slice(0, 20000) });
	};

	// Plain object of headers with case-insensitive helpers that do not show
	// up in JSON or Object.keys.
	const headerObject = (h) => {
		const keys = (n) => Object.keys(h).filter((k) => k.toLowerCase() === String(n).toLowerCase());
		Object.defineProperties(h, {
			get: { value: (n) => { const k = keys(n); return k.length ? h[k[k.length - 1]] : undefined; } },
			has: { value: (n) => keys(n).length > 0 },
			set: { value: (n, v) => { keys(n).forEach((k) => delete h[k]); h[String(n)] = String(v); } },
			remove: { value: (n) => keys(n).forEach((k) => delete h[k]) }
		});
		return h;
	};
	const freeze = (o) => {
		Object.values(o).forEach((v) => v && typeof v === 'object' && freeze(v));
		return Object.freeze(o);
	};

	const request = input.request;
	headerObject(request.headers);
	if (input.phase !== 'pre') freeze(request);

	let response;
	if (input.response) {
		const r = input.response;
		const headers = {};
		for (const [k, v] of r.headers) headers[k] = k in headers ? headers[k] + ', ' + v : v;
		response = freeze({
			status: r.status,
			statusText: r.statusText,
			headers: headerObject(headers),
			body: body || '',
			time: r.time,
			json() {
				return JSON.parse(this.body);
			}
		});
	}

	const asString = (v) => (v === undefined || v === null ? '' : typeof v === 'string' ? v : show(v));
	globalThis.knock = Object.freeze({
		request,
		response,
		vars: Object.freeze({
			get(name) {
				name = String(name);
				return vars.has(name) ? vars.get(name).value : envGet(name);
			},
			set(name, value, opts) {
				name = String(name);
				vars.delete(name);
				vars.set(name, { name, value: asString(value), persist: !!(opts && opts.persist) });
			}
		}),
		env: Object.freeze({ get: (name) => envGet(String(name)) }),
		test(name, fn) {
			try {
				fn();
				tests.push({ name: String(name), passed: true, error: null });
			} catch (e) {
				tests.push({ name: String(name), passed: false, error: failure(e) });
			}
		},
		assert(cond, message) {
			if (!cond) throw new Error(message === undefined ? 'assertion failed' : String(message));
		}
	});
	globalThis.console = Object.freeze({
		log: logger('log'),
		info: logger('info'),
		debug: logger('log'),
		warn: logger('warn'),
		error: logger('error')
	});

	return () =>
		JSON.stringify({
			tests,
			logs,
			vars: [...vars.values()],
			request:
				input.phase === 'pre'
					? {
							method: String(request.method),
							url: String(request.url),
							headers: Object.fromEntries(Object.entries(request.headers || {}).map(([k, v]) => [k, asString(v)])),
							body: asString(request.body)
						}
					: null
		});
});

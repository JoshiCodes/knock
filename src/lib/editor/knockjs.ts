import { autocompletion, type Completion, type CompletionContext } from '@codemirror/autocomplete';
import type { Extension } from '@codemirror/state';

// Members of the `knock` object scripts get, see crates/knock-core/src/script.rs.
const fn = (label: string, detail: string, info: string): Completion => ({ label, detail, info, type: 'function', apply: label });
const prop = (label: string, info: string): Completion => ({ label, info, type: 'property' });

const headers = [
	fn('get', '(name)', 'Header value, any case'),
	fn('set', '(name, value)', 'Replace a header (before send only)'),
	fn('remove', '(name)', 'Drop a header (before send only)'),
	fn('has', '(name)', 'Whether the header is there')
];

const MEMBERS: Record<string, Completion[]> = {
	knock: [
		prop('request', 'method, url, headers, body. Writable before send'),
		prop('response', 'status, statusText, headers, body, time, json(). After response only'),
		prop('vars', 'get / set runtime variables'),
		prop('env', 'Read resolved variables, secrets stay hidden'),
		fn('test', '(name, fn)', 'A named test, fails when fn throws'),
		fn('assert', '(condition, message)', 'Throws when the condition is false')
	],
	'knock.request': [prop('method', 'HTTP method'), prop('url', 'URL as written, with {{vars}}'), prop('headers', 'Plain object of headers'), prop('body', 'Body text')],
	'knock.request.headers': headers,
	'knock.response': [
		prop('status', 'Status code'),
		prop('statusText', 'Reason phrase'),
		prop('headers', 'Plain object of headers'),
		prop('body', 'Body text'),
		prop('time', 'Total time in ms'),
		fn('json', '()', 'Body parsed as JSON')
	],
	'knock.response.headers': headers,
	'knock.vars': [fn('get', '(name)', 'Runtime value, else the resolved variable'), fn('set', '(name, value, { persist })', 'Set a runtime variable, like an extract rule')],
	'knock.env': [fn('get', '(name)', 'Resolved variable; undefined for secrets')],
	console: ['log', 'info', 'warn', 'error'].map((l) => fn(l, '(...values)', 'Shows in the response under Tests'))
};

function complete(ctx: CompletionContext) {
	const m = ctx.matchBefore(/(?:knock|console)(?:\.\w+)*\.\w*$|\bkn\w*$/);
	if (!m) return null;
	const text = m.text;
	const dot = text.lastIndexOf('.');
	if (dot < 0) {
		if (!ctx.explicit && text.length < 2) return null;
		return { from: m.from, options: [{ label: 'knock', type: 'variable', info: 'Request, response, variables and tests' }] };
	}
	const options = MEMBERS[text.slice(0, dot)];
	if (!options) return null;
	return { from: m.from + dot + 1, options, validFor: /^\w*$/ };
}

export const knockCompletions: Extension = autocompletion({ override: [complete], icons: false });

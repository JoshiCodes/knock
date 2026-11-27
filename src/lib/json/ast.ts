// A JSON tree that keeps what JSON.parse throws away: key order with
// duplicates, number text (so 2^53+1 survives), and bare `{{var}}` values.

export type JNode =
	| { id: number; kind: 'object'; entries: JEntry[] }
	| { id: number; kind: 'array'; items: JNode[] }
	| { id: number; kind: 'string'; value: string }
	| { id: number; kind: 'number'; raw: string }
	| { id: number; kind: 'boolean'; value: boolean }
	| { id: number; kind: 'null' }
	| { id: number; kind: 'variable'; name: string };

export interface JEntry {
	id: number;
	key: string;
	value: JNode;
}

export type Kind = JNode['kind'];
export const KINDS: Kind[] = ['string', 'number', 'boolean', 'null', 'object', 'array', 'variable'];

let nextId = 1;
export const nid = () => nextId++;

export class ParseError extends Error {
	constructor(
		message: string,
		public offset: number,
		public line: number,
		public column: number
	) {
		super(`${message} at line ${line}, column ${column}`);
	}
}

const NUM = /-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?/y;

export function parse(text: string, opts: { comments?: boolean } = {}): JNode | null {
	let i = 0;
	const n = text.length;

	const fail = (msg: string): never => {
		let line = 1;
		let col = 1;
		for (let k = 0; k < i && k < n; k++) {
			if (text[k] === '\n') {
				line++;
				col = 1;
			} else col++;
		}
		throw new ParseError(msg, i, line, col);
	};

	const ws = () => {
		for (;;) {
			while (i < n && (text[i] === ' ' || text[i] === '\t' || text[i] === '\n' || text[i] === '\r')) i++;
			if (opts.comments && text[i] === '/' && text[i + 1] === '/') {
				while (i < n && text[i] !== '\n') i++;
				continue;
			}
			if (opts.comments && text[i] === '/' && text[i + 1] === '*') {
				const end = text.indexOf('*/', i + 2);
				if (end < 0) fail('unterminated comment');
				i = end + 2;
				continue;
			}
			break;
		}
	};

	const str = (): string => {
		i++; // opening quote
		let out = '';
		let start = i;
		for (;;) {
			if (i >= n) fail('unterminated string');
			const c = text.charCodeAt(i);
			if (c === 34 /* " */) {
				out += text.slice(start, i);
				i++;
				return out;
			}
			if (c === 10 /* \n */) fail('line break in string');
			if (c !== 92 /* \ */) {
				i++;
				continue;
			}
			out += text.slice(start, i);
			const e = text[i + 1];
			i += 2;
			switch (e) {
				case '"':
					out += '"';
					break;
				case '\\':
					out += '\\';
					break;
				case '/':
					out += '/';
					break;
				case 'b':
					out += '\b';
					break;
				case 'f':
					out += '\f';
					break;
				case 'n':
					out += '\n';
					break;
				case 'r':
					out += '\r';
					break;
				case 't':
					out += '\t';
					break;
				case 'u': {
					const hex = text.slice(i, i + 4);
					if (!/^[0-9a-fA-F]{4}$/.test(hex)) fail('bad unicode escape');
					out += String.fromCharCode(parseInt(hex, 16));
					i += 4;
					break;
				}
				default:
					i -= 1;
					fail('bad escape');
			}
			start = i;
		}
	};

	const value = (): JNode => {
		ws();
		if (i >= n) fail('unexpected end');
		const c = text[i];
		if (c === '{') {
			if (text[i + 1] === '{') {
				const end = text.indexOf('}}', i + 2);
				if (end < 0) fail('unterminated variable');
				const name = text.slice(i + 2, end).trim();
				i = end + 2;
				return { id: nid(), kind: 'variable', name };
			}
			i++;
			const entries: JEntry[] = [];
			ws();
			if (text[i] === '}') {
				i++;
				return { id: nid(), kind: 'object', entries };
			}
			for (;;) {
				ws();
				if (opts.comments && text[i] === '}') {
					i++;
					break;
				}
				if (text[i] !== '"') fail('expected a key in double quotes');
				const key = str();
				ws();
				if (text[i] !== ':') fail("expected ':'");
				i++;
				entries.push({ id: nid(), key, value: value() });
				ws();
				if (text[i] === ',') {
					i++;
					continue;
				}
				if (text[i] === '}') {
					i++;
					break;
				}
				fail("expected ',' or '}'");
			}
			return { id: nid(), kind: 'object', entries };
		}
		if (c === '[') {
			i++;
			const items: JNode[] = [];
			ws();
			if (text[i] === ']') {
				i++;
				return { id: nid(), kind: 'array', items };
			}
			for (;;) {
				ws();
				if (opts.comments && text[i] === ']') {
					i++;
					break;
				}
				items.push(value());
				ws();
				if (text[i] === ',') {
					i++;
					continue;
				}
				if (text[i] === ']') {
					i++;
					break;
				}
				fail("expected ',' or ']'");
			}
			return { id: nid(), kind: 'array', items };
		}
		if (c === '"') return { id: nid(), kind: 'string', value: str() };
		NUM.lastIndex = i;
		const m = NUM.exec(text);
		if (m && m[0].length) {
			i += m[0].length;
			return { id: nid(), kind: 'number', raw: m[0] };
		}
		if (text.startsWith('true', i)) {
			i += 4;
			return { id: nid(), kind: 'boolean', value: true };
		}
		if (text.startsWith('false', i)) {
			i += 5;
			return { id: nid(), kind: 'boolean', value: false };
		}
		if (text.startsWith('null', i)) {
			i += 4;
			return { id: nid(), kind: 'null' };
		}
		return fail('unexpected character');
	};

	ws();
	if (i >= n) return null;
	const root = value();
	ws();
	if (i < n) fail('unexpected text after the value');
	return root;
}

export function hasComments(text: string): boolean {
	let inStr = false;
	for (let i = 0; i < text.length; i++) {
		const c = text[i];
		if (inStr) {
			if (c === '\\') i++;
			else if (c === '"') inStr = false;
		} else if (c === '"') inStr = true;
		else if (c === '/' && (text[i + 1] === '/' || text[i + 1] === '*')) return true;
	}
	return false;
}

export function detectIndent(text: string): string {
	const m = /\n([ \t]+)\S/.exec(text);
	return m ? (m[1].startsWith('\t') ? '\t' : ' '.repeat(Math.min(m[1].length, 8))) : '  ';
}

export function serialize(node: JNode | null, indent = '  ', depth = 0): string {
	if (!node) return '';
	const pad = indent ? '\n' + indent.repeat(depth + 1) : '';
	const end = indent ? '\n' + indent.repeat(depth) : '';
	const sep = indent ? ': ' : ':';
	switch (node.kind) {
		case 'object':
			if (!node.entries.length) return '{}';
			return `{${node.entries.map((e) => `${pad}${JSON.stringify(e.key)}${sep}${serialize(e.value, indent, depth + 1)}`).join(',')}${end}}`;
		case 'array':
			if (!node.items.length) return '[]';
			return `[${node.items.map((v) => `${pad}${serialize(v, indent, depth + 1)}`).join(',')}${end}]`;
		case 'string':
			return JSON.stringify(node.value);
		case 'number':
			return node.raw || '0';
		case 'boolean':
			return String(node.value);
		case 'null':
			return 'null';
		case 'variable':
			return `{{${node.name}}}`;
	}
}

/** Builds a tree from a plain JS value (clipboard paste, response pick). */
export function fromValue(v: unknown): JNode {
	if (v === null || v === undefined) return { id: nid(), kind: 'null' };
	if (Array.isArray(v)) return { id: nid(), kind: 'array', items: v.map(fromValue) };
	switch (typeof v) {
		case 'string':
			return { id: nid(), kind: 'string', value: v };
		case 'number':
			return { id: nid(), kind: 'number', raw: String(v) };
		case 'bigint':
			return { id: nid(), kind: 'number', raw: v.toString() };
		case 'boolean':
			return { id: nid(), kind: 'boolean', value: v };
		case 'object':
			return {
				id: nid(),
				kind: 'object',
				entries: Object.entries(v as object).map(([key, value]) => ({ id: nid(), key, value: fromValue(value) }))
			};
		default:
			return { id: nid(), kind: 'string', value: String(v) };
	}
}

export function clone(node: JNode): JNode {
	switch (node.kind) {
		case 'object':
			return { ...node, id: nid(), entries: node.entries.map((e) => ({ id: nid(), key: e.key, value: clone(e.value) })) };
		case 'array':
			return { ...node, id: nid(), items: node.items.map(clone) };
		default:
			return { ...node, id: nid() };
	}
}

export function empty(kind: Kind): JNode {
	switch (kind) {
		case 'object':
			return { id: nid(), kind, entries: [] };
		case 'array':
			return { id: nid(), kind, items: [] };
		case 'string':
			return { id: nid(), kind, value: '' };
		case 'number':
			return { id: nid(), kind, raw: '0' };
		case 'boolean':
			return { id: nid(), kind, value: false };
		case 'null':
			return { id: nid(), kind };
		case 'variable':
			return { id: nid(), kind, name: '' };
	}
}

export interface Converted {
	node: JNode;
	/** Set when information was dropped and the user should confirm. */
	loss?: string;
}

/** Changes the type of a node, keeping as much of the value as possible. */
export function convert(node: JNode, to: Kind): Converted {
	if (node.kind === to) return { node };
	const id = node.id;
	const text = scalarText(node);
	switch (to) {
		case 'string':
			if (node.kind === 'object' || node.kind === 'array')
				return { node: { id, kind: 'string', value: serialize(node, '') } };
			return { node: { id, kind: 'string', value: text ?? '' } };
		case 'number': {
			const t = (text ?? '').trim();
			if (/^-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?$/.test(t)) return { node: { id, kind: 'number', raw: t } };
			if (node.kind === 'boolean') return { node: { id, kind: 'number', raw: node.value ? '1' : '0' } };
			return { node: { id, kind: 'number', raw: '0' }, loss: describeLoss(node, 'number') };
		}
		case 'boolean': {
			const t = (text ?? '').trim().toLowerCase();
			if (t === 'true' || t === '1') return { node: { id, kind: 'boolean', value: true } };
			if (t === 'false' || t === '0' || t === '') return { node: { id, kind: 'boolean', value: false } };
			return { node: { id, kind: 'boolean', value: true }, loss: describeLoss(node, 'boolean') };
		}
		case 'null':
			return {
				node: { id, kind: 'null' },
				loss: node.kind === 'string' && node.value === '' ? undefined : describeLoss(node, 'null')
			};
		case 'variable': {
			const m = /^\{\{\s*([^{}]+?)\s*\}\}$/.exec(text ?? '');
			if (m) return { node: { id, kind: 'variable', name: m[1] } };
			if (node.kind === 'string' && /^[\w.$-]*$/.test(node.value)) return { node: { id, kind: 'variable', name: node.value } };
			return { node: { id, kind: 'variable', name: '' }, loss: describeLoss(node, 'variable') };
		}
		case 'object':
		case 'array': {
			if (node.kind === 'string') {
				try {
					const parsed = parse(node.value);
					if (parsed && parsed.kind === to) return { node: { ...parsed, id } };
				} catch {
					/* not JSON text */
				}
			}
			if (to === 'array' && node.kind === 'object') {
				return { node: { id, kind: 'array', items: node.entries.map((e) => e.value) }, loss: 'Keys are dropped.' };
			}
			if (to === 'object' && node.kind === 'array') {
				return {
					node: { id, kind: 'object', entries: node.items.map((v, i) => ({ id: nid(), key: String(i), value: v })) }
				};
			}
			if (to === 'array' && node.kind !== 'null' && !(node.kind === 'string' && node.value === '')) {
				return { node: { id, kind: 'array', items: [{ ...node, id: nid() } as JNode] } };
			}
			return {
				node: empty(to),
				loss: node.kind === 'null' || (node.kind === 'string' && node.value === '') ? undefined : describeLoss(node, to)
			};
		}
	}
}

function scalarText(node: JNode): string | null {
	switch (node.kind) {
		case 'string':
			return node.value;
		case 'number':
			return node.raw;
		case 'boolean':
			return String(node.value);
		case 'null':
			return 'null';
		case 'variable':
			return `{{${node.name}}}`;
		default:
			return null;
	}
}

function describeLoss(node: JNode, to: string): string {
	const preview = node.kind === 'object' || node.kind === 'array' ? serialize(node, '').slice(0, 60) : scalarText(node);
	return `${preview} cannot be turned into ${to}; the value would be lost.`;
}

/** JSONPath of a node, for "copy path". */
export function pathTo(root: JNode, target: number): string | null {
	const walk = (n: JNode, path: string): string | null => {
		if (n.id === target) return path;
		if (n.kind === 'object') {
			for (const e of n.entries) {
				const p = /^[A-Za-z_$][\w$]*$/.test(e.key) ? `${path}.${e.key}` : `${path}[${JSON.stringify(e.key)}]`;
				if (e.id === target) return p;
				const r = walk(e.value, p);
				if (r) return r;
			}
		} else if (n.kind === 'array') {
			for (let i = 0; i < n.items.length; i++) {
				const r = walk(n.items[i], `${path}[${i}]`);
				if (r) return r;
			}
		}
		return null;
	};
	return walk(root, '$');
}

/** Plain JS value of a tree; variables become their template text. */
export function toValue(n: JNode): unknown {
	switch (n.kind) {
		case 'object':
			return Object.fromEntries(n.entries.map((e) => [e.key, toValue(e.value)]));
		case 'array':
			return n.items.map(toValue);
		case 'string':
			return n.value;
		case 'number': {
			const x = Number(n.raw);
			return Number.isSafeInteger(x) || !/^-?\d+$/.test(n.raw) ? x : n.raw;
		}
		case 'boolean':
			return n.value;
		case 'null':
			return null;
		case 'variable':
			return `{{${n.name}}}`;
	}
}

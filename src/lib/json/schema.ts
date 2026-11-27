// The subset of JSON Schema that helps while typing a body: properties,
// required, type, enum/const, items, $ref (local), allOf/oneOf/anyOf for
// suggestions, plus a handful of constraints for validation.

import type { JNode } from './ast';

export type Schema = {
	$ref?: string;
	type?: string | string[];
	properties?: Record<string, Schema>;
	required?: string[];
	additionalProperties?: boolean | Schema;
	items?: Schema | Schema[];
	enum?: unknown[];
	const?: unknown;
	description?: string;
	title?: string;
	format?: string;
	default?: unknown;
	example?: unknown;
	examples?: unknown[];
	minimum?: number;
	maximum?: number;
	minLength?: number;
	maxLength?: number;
	pattern?: string;
	minItems?: number;
	maxItems?: number;
	allOf?: Schema[];
	oneOf?: Schema[];
	anyOf?: Schema[];
	nullable?: boolean;
	[k: string]: unknown;
};

export class SchemaCtx {
	constructor(public root: Schema) {}

	resolve(s: Schema | undefined, depth = 0): Schema | undefined {
		if (!s || depth > 20) return s;
		if (s.$ref && s.$ref.startsWith('#')) {
			const target = this.pointer(s.$ref.slice(1));
			const { $ref: _, ...rest } = s;
			return this.resolve({ ...(target as Schema), ...rest }, depth + 1);
		}
		if (s.allOf?.length) {
			const merged: Schema = { ...s, allOf: undefined };
			for (const part of s.allOf) {
				const p = this.resolve(part, depth + 1) ?? {};
				merged.properties = { ...(merged.properties ?? {}), ...(p.properties ?? {}) };
				merged.required = [...(merged.required ?? []), ...(p.required ?? [])];
				merged.type ??= p.type;
			}
			return merged;
		}
		return s;
	}

	private pointer(ptr: string): unknown {
		let cur: unknown = this.root;
		for (const raw of ptr.split('/').filter(Boolean)) {
			const key = raw.replace(/~1/g, '/').replace(/~0/g, '~');
			if (cur && typeof cur === 'object') cur = (cur as Record<string, unknown>)[decodeURIComponent(key)];
			else return undefined;
		}
		return cur;
	}

	/** Properties offered for an object, including those of oneOf/anyOf branches. */
	properties(s: Schema | undefined): Record<string, Schema> {
		const r = this.resolve(s);
		if (!r) return {};
		const out: Record<string, Schema> = { ...(r.properties ?? {}) };
		for (const branch of [...(r.oneOf ?? []), ...(r.anyOf ?? [])]) {
			Object.assign(out, this.resolve(branch)?.properties ?? {});
		}
		return out;
	}

	child(s: Schema | undefined, key: string | number): Schema | undefined {
		const r = this.resolve(s);
		if (!r) return undefined;
		if (typeof key === 'number') {
			if (Array.isArray(r.items)) return this.resolve(r.items[key]);
			return this.resolve(r.items);
		}
		const p = this.properties(r)[key];
		if (p) return this.resolve(p);
		if (typeof r.additionalProperties === 'object') return this.resolve(r.additionalProperties);
		return undefined;
	}

	types(s: Schema | undefined): string[] {
		const r = this.resolve(s);
		if (!r) return [];
		const t = Array.isArray(r.type) ? r.type : r.type ? [r.type] : [];
		if (!t.length) {
			if (r.properties) return ['object'];
			if (r.items) return ['array'];
			if (r.enum?.length) return [...new Set(r.enum.map(jsonType))];
		}
		return r.nullable ? [...t, 'null'] : t;
	}

	/** Example value for a new field: default, example, first enum, or an empty value of the type. */
	sample(s: Schema | undefined, depth = 0): unknown {
		const r = this.resolve(s);
		if (!r || depth > 6) return '';
		if (r.default !== undefined) return r.default;
		if (r.example !== undefined) return r.example;
		if (r.examples?.length) return r.examples[0];
		if (r.const !== undefined) return r.const;
		if (r.enum?.length) return r.enum[0];
		const t = this.types(r)[0];
		switch (t) {
			case 'object': {
				const out: Record<string, unknown> = {};
				for (const k of r.required ?? []) out[k] = this.sample(this.properties(r)[k], depth + 1);
				return out;
			}
			case 'array':
				return [];
			case 'integer':
			case 'number':
				return r.minimum ?? 0;
			case 'boolean':
				return false;
			case 'null':
				return null;
			default:
				if (r.format === 'email') return 'user@example.com';
				if (r.format === 'date-time') return new Date().toISOString();
				if (r.format === 'date') return new Date().toISOString().slice(0, 10);
				if (r.format === 'uuid') return '{{$uuid}}';
				return '';
		}
	}
}

export function jsonType(v: unknown): string {
	if (v === null) return 'null';
	if (Array.isArray(v)) return 'array';
	if (typeof v === 'number') return Number.isInteger(v) ? 'integer' : 'number';
	return typeof v;
}

function nodeType(n: JNode): string {
	switch (n.kind) {
		case 'number':
			return /^-?\d+$/.test(n.raw) ? 'integer' : 'number';
		default:
			return n.kind;
	}
}

function scalar(n: JNode): unknown {
	switch (n.kind) {
		case 'string':
			return n.value;
		case 'number':
			return Number(n.raw);
		case 'boolean':
			return n.value;
		case 'null':
			return null;
		default:
			return undefined;
	}
}

export interface Issues {
	/** Problems per node id. */
	nodes: Map<number, string[]>;
	/** Missing required keys per object node id. */
	missing: Map<number, string[]>;
}

export function validate(ctx: SchemaCtx, root: JNode | null): Issues {
	const issues: Issues = { nodes: new Map(), missing: new Map() };
	const add = (id: number, msg: string) => {
		const l = issues.nodes.get(id) ?? [];
		l.push(msg);
		issues.nodes.set(id, l);
	};
	const walk = (n: JNode, s: Schema | undefined) => {
		const r = ctx.resolve(s);
		if (!r) return;
		if (n.kind === 'variable') return; // resolved at send time
		const allowed = ctx.types(r);
		const t = nodeType(n);
		if (allowed.length && !allowed.includes(t) && !(t === 'integer' && allowed.includes('number'))) {
			add(n.id, `expected ${allowed.join(' or ')}, got ${t}`);
			return;
		}
		const v = scalar(n);
		if (r.enum && v !== undefined && !r.enum.some((e) => e === v)) add(n.id, `must be one of ${r.enum.map((e) => JSON.stringify(e)).join(', ')}`);
		if (r.const !== undefined && v !== undefined && r.const !== v) add(n.id, `must be ${JSON.stringify(r.const)}`);
		if (n.kind === 'string' && !/\{\{/.test(n.value)) {
			if (r.minLength !== undefined && n.value.length < r.minLength) add(n.id, `at least ${r.minLength} characters`);
			if (r.maxLength !== undefined && n.value.length > r.maxLength) add(n.id, `at most ${r.maxLength} characters`);
			if (r.pattern) {
				try {
					if (!new RegExp(r.pattern, 'u').test(n.value)) add(n.id, `must match ${r.pattern}`);
				} catch {
					/* pattern uses syntax JS does not know; skip */
				}
			}
			if (r.format === 'email' && n.value && !/^[^@\s]+@[^@\s]+$/.test(n.value)) add(n.id, 'not an e-mail address');
		}
		if (n.kind === 'number') {
			const x = Number(n.raw);
			if (r.minimum !== undefined && x < r.minimum) add(n.id, `minimum ${r.minimum}`);
			if (r.maximum !== undefined && x > r.maximum) add(n.id, `maximum ${r.maximum}`);
		}
		if (n.kind === 'object') {
			const keys = new Set(n.entries.map((e) => e.key));
			const missing = (r.required ?? []).filter((k) => !keys.has(k));
			if (missing.length) issues.missing.set(n.id, missing);
			const props = ctx.properties(r);
			for (const e of n.entries) {
				if (r.additionalProperties === false && !(e.key in props)) add(e.value.id, `"${e.key}" is not allowed here`);
				walk(e.value, ctx.child(r, e.key));
			}
		}
		if (n.kind === 'array') {
			if (r.minItems !== undefined && n.items.length < r.minItems) add(n.id, `at least ${r.minItems} items`);
			if (r.maxItems !== undefined && n.items.length > r.maxItems) add(n.id, `at most ${r.maxItems} items`);
			n.items.forEach((it, i) => walk(it, ctx.child(r, i)));
		}
	};
	if (root) walk(root, ctx.root);
	return issues;
}

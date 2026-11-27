import { autocompletion, closeBrackets, closeBracketsKeymap, completionKeymap, type CompletionContext } from '@codemirror/autocomplete';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { json, jsonParseLinter } from '@codemirror/lang-json';
import { xml } from '@codemirror/lang-xml';
import { html } from '@codemirror/lang-html';
import { javascript } from '@codemirror/lang-javascript';
import {
	bracketMatching,
	foldGutter,
	foldKeymap,
	HighlightStyle,
	indentOnInput,
	syntaxHighlighting
} from '@codemirror/language';
import { linter, lintGutter, type Diagnostic } from '@codemirror/lint';
import { highlightSelectionMatches, search, searchKeymap } from '@codemirror/search';
import { EditorState, StateEffect, type Extension } from '@codemirror/state';
import {
	Decoration,
	EditorView,
	hoverTooltip,
	keymap,
	lineNumbers,
	MatchDecorator,
	placeholder as cmPlaceholder,
	ViewPlugin,
	type DecorationSet,
	type ViewUpdate,
	drawSelection,
	highlightActiveLine,
	highlightActiveLineGutter
} from '@codemirror/view';
import { tags as t } from '@lezer/highlight';
import type { VarInfo } from '$lib/types';
import { varsStore } from '$lib/state/vars.svelte';

export type Lang = 'json' | 'jsonc' | 'xml' | 'html' | 'javascript' | 'graphql' | 'text';

export const highlight = HighlightStyle.define([
	{ tag: t.propertyName, color: 'var(--method-get)' },
	{ tag: [t.string, t.special(t.string)], color: 'var(--status-ok)' },
	{ tag: [t.number, t.integer, t.float], color: 'var(--method-post)' },
	{ tag: [t.bool, t.null, t.atom], color: 'var(--method-put)' },
	{ tag: [t.keyword, t.operatorKeyword, t.definitionKeyword, t.modifier], color: 'var(--method-put)' },
	{ tag: [t.tagName, t.typeName], color: 'var(--method-patch)' },
	{ tag: [t.attributeName], color: 'var(--method-post)' },
	{ tag: [t.attributeValue], color: 'var(--status-ok)' },
	{ tag: [t.comment, t.lineComment, t.blockComment], color: 'var(--k-text-subtle)', fontStyle: 'italic' },
	{ tag: [t.punctuation, t.bracket, t.separator, t.brace, t.squareBracket], color: 'var(--k-text-muted)' },
	{ tag: [t.variableName, t.function(t.variableName)], color: 'var(--k-text)' },
	{ tag: t.invalid, color: 'var(--method-delete)' }
]);

// ---------------------------------------------------------------- variables

export const refreshVars = StateEffect.define<null>();

function isDefined(name: string, vars: Map<string, VarInfo>): boolean {
	if (name.startsWith('$')) return true;
	if (name.startsWith('secret.') || name.startsWith('oauth.')) return true;
	return vars.has(name);
}

function isMissing(name: string): boolean {
	return varsStore.ready && !isDefined(name, varsStore.map);
}

const varMatcher = new MatchDecorator({
	regexp: /\{\{\s*([^{}]+?)\s*\}\}/g,
	decoration: (m) =>
		Decoration.mark({
			class: isMissing(m[1]) ? 'cm-var-missing' : 'cm-var',
			attributes: { 'data-var': m[1] }
		})
});

/** Editors that want a redraw when the variable set changes. */
export const liveViews = new Set<EditorView>();

const varHighlighter = ViewPlugin.fromClass(
	class {
		decorations: DecorationSet;
		constructor(readonly view: EditorView) {
			this.decorations = varMatcher.createDeco(view);
			liveViews.add(view);
		}
		update(u: ViewUpdate) {
			if (u.transactions.some((tr) => tr.effects.some((e) => e.is(refreshVars)))) {
				this.decorations = varMatcher.createDeco(u.view);
			} else {
				this.decorations = varMatcher.updateDeco(u, this.decorations);
			}
		}
		destroy() {
			liveViews.delete(this.view);
		}
	},
	{ decorations: (v) => v.decorations }
);

export function redrawVars() {
	for (const v of liveViews) v.dispatch({ effects: refreshVars.of(null) });
}

const varHover = hoverTooltip((view, pos) => {
	const line = view.state.doc.lineAt(pos);
	const re = /\{\{\s*([^{}]+?)\s*\}\}/g;
	let m: RegExpExecArray | null;
	while ((m = re.exec(line.text))) {
		const from = line.from + m.index;
		const to = from + m[0].length;
		if (pos < from || pos > to) continue;
		const name = m[1];
		return {
			pos: from,
			end: to,
			above: true,
			create: () => ({ dom: varTooltip(name) })
		};
	}
	return null;
});

export function varTooltip(name: string): HTMLElement {
	const dom = document.createElement('div');
	dom.className = 'k-var-tip';
	const info = varsStore.map.get(name);
	const title = document.createElement('div');
	title.className = 'k-var-tip-name';
	title.textContent = name;
	dom.append(title);
	const val = document.createElement('div');
	val.className = 'k-var-tip-value';
	const meta = document.createElement('div');
	meta.className = 'k-var-tip-meta';
	if (name.startsWith('$')) {
		val.textContent = varsStore.dynamic.find(([n]) => name.startsWith(n.replace('(...)', '')))?.[1] ?? 'dynamic value';
		meta.textContent = 'generated when sent';
	} else if (name.startsWith('secret.')) {
		val.textContent = '••••••';
		meta.textContent = 'secret, from keyring or secrets file';
	} else if (name.startsWith('oauth.')) {
		val.textContent = 'token from the OAuth store';
		meta.textContent = 'oauth';
	} else if (!info) {
		val.textContent = 'not defined';
		val.classList.add('missing');
		meta.textContent = varsStore.ready ? 'will be sent as literal text' : '';
	} else {
		val.textContent = info.secret && varsStore.mask ? '••••••' : info.value ?? '';
		meta.textContent = `${info.scope}${info.source && info.source !== info.scope ? ' · ' + info.source : ''}${info.problem ? ' · ' + info.problem : ''}`;
	}
	dom.append(val, meta);
	return dom;
}

function varCompletions(ctx: CompletionContext) {
	const before = ctx.matchBefore(/\{\{[\w.$-]*/);
	if (!before) return null;
	const options = [
		...[...varsStore.map.values()].map((v) => ({
			label: v.name,
			detail: v.scope ?? '',
			info: v.secret && varsStore.mask ? '••••••' : (v.value ?? ''),
			apply: v.name + '}}',
			type: 'variable'
		})),
		...varsStore.dynamic.map(([n, d]) => ({
			label: n,
			detail: 'dynamic',
			info: d,
			apply: (n.endsWith('(...)') ? n.replace('...', '') : n) + '}}',
			type: 'function'
		}))
	];
	return { from: before.from + 2, options, validFor: /^[\w.$-]*$/ };
}

export function variables(): Extension {
	return [varHighlighter, varHover];
}

// ---------------------------------------------------------------- json lint

/** Lints JSON after replacing `{{var}}` placeholders so templates stay valid. */
function templateJsonLinter(jsonc: () => boolean) {
	const base = jsonParseLinter();
	return (view: EditorView): Diagnostic[] => {
		const text = view.state.doc.toString();
		if (!text.trim()) return [];
		const masked = maskTemplate(text, jsonc());
		if (masked === text) return base(view);
		const tmp = new EditorView({ state: EditorState.create({ doc: masked }) });
		try {
			return base(tmp);
		} finally {
			tmp.destroy();
		}
	};
}

/** Same length as the input, so diagnostic positions still line up. */
export function maskTemplate(text: string, jsonc: boolean): string {
	let out = text.replace(/\{\{[^{}]*\}\}/g, (m, offset: number) => {
		// Inside a string keep characters; bare placeholder becomes a number.
		const before = text.slice(0, offset);
		const quotes = (before.match(/(?<!\\)"/g) ?? []).length;
		if (quotes % 2 === 1) return 'x'.repeat(m.length);
		return '0'.padEnd(m.length, ' ');
	});
	if (jsonc) {
		out = out
			.replace(/\/\/[^\n]*/g, (m) => ' '.repeat(m.length))
			.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, ' '))
			.replace(/,(\s*[}\]])/g, ' $1');
	}
	return out;
}

// ---------------------------------------------------------------- assemble

export interface EditorOptions {
	lang: Lang;
	readonly?: boolean;
	singleLine?: boolean;
	lineNumbers?: boolean;
	placeholder?: string;
	vars?: boolean;
	onSubmit?: () => void;
	jsonc?: () => boolean;
	extra?: Extension[];
}

function language(lang: Lang): Extension {
	switch (lang) {
		case 'json':
		case 'jsonc':
			return json();
		case 'xml':
			return xml();
		case 'html':
			return html();
		case 'javascript':
			return javascript();
		default:
			return [];
	}
}

export function extensions(o: EditorOptions): Extension[] {
	const ext: Extension[] = [
		syntaxHighlighting(highlight),
		language(o.lang),
		drawSelection(),
		EditorView.lineWrapping
	];
	if (o.singleLine) {
		ext.push(
			EditorState.transactionFilter.of((tr) => (tr.newDoc.lines > 1 ? [] : tr)),
			EditorView.domEventHandlers({
				paste: (e, view) => {
					const text = e.clipboardData?.getData('text/plain');
					if (text && text.includes('\n')) {
						e.preventDefault();
						view.dispatch(view.state.replaceSelection(text.replace(/\s*\n\s*/g, ' ')));
						return true;
					}
					return false;
				}
			})
		);
	} else {
		ext.push(
			history(),
			bracketMatching(),
			closeBrackets(),
			indentOnInput(),
			highlightSelectionMatches(),
			search({ top: true }),
			keymap.of([...closeBracketsKeymap, ...searchKeymap, ...foldKeymap, ...historyKeymap, indentWithTab])
		);
		if (o.lineNumbers !== false) {
			ext.push(lineNumbers(), foldGutter(), highlightActiveLine(), highlightActiveLineGutter());
		}
	}
	if (o.singleLine) ext.push(history(), keymap.of(historyKeymap));
	ext.push(keymap.of([...completionKeymap, ...defaultKeymap]));
	if (o.onSubmit) {
		const submit = o.onSubmit;
		ext.unshift(
			keymap.of([
				{
					key: 'Mod-Enter',
					run: () => {
						submit();
						return true;
					}
				},
				...(o.singleLine
					? [
							{
								key: 'Enter',
								run: () => {
									submit();
									return true;
								}
							}
						]
					: [])
			])
		);
	}
	if (o.placeholder) ext.push(cmPlaceholder(o.placeholder));
	if (o.readonly) ext.push(EditorState.readOnly.of(true), EditorView.editable.of(true));
	if (o.vars !== false) {
		ext.push(variables(), autocompletion({ override: [varCompletions], icons: false }));
	}
	if ((o.lang === 'json' || o.lang === 'jsonc') && !o.readonly) {
		ext.push(lintGutter(), linter(templateJsonLinter(o.jsonc ?? (() => o.lang === 'jsonc')), { delay: 300 }));
	}
	if (o.extra) ext.push(...o.extra);
	return ext;
}


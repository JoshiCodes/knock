<script lang="ts">
	import { EditorState, type Extension } from '@codemirror/state';
	import { EditorView } from '@codemirror/view';
	import { onMount } from 'svelte';
	import { extensions, type Lang } from './cm';

	interface Props {
		value: string;
		lang?: Lang;
		readonly?: boolean;
		singleLine?: boolean;
		lineNumbers?: boolean;
		placeholder?: string;
		vars?: boolean;
		jsonc?: boolean;
		class?: string;
		onsubmit?: () => void;
		onchange?: (v: string) => void;
		onview?: (v: EditorView) => void;
		extra?: Extension[];
	}

	let {
		value = $bindable(),
		lang = 'text',
		readonly = false,
		singleLine = false,
		lineNumbers = true,
		placeholder,
		vars = true,
		jsonc = false,
		class: klass = '',
		onsubmit,
		onchange,
		onview,
		extra
	}: Props = $props();

	let host: HTMLDivElement;
	let view: EditorView | undefined;
	let jsoncNow = () => jsonc;

	function build() {
		view?.destroy();
		view = new EditorView({
			parent: host,
			state: EditorState.create({
				doc: value ?? '',
				extensions: [
					extensions({
						lang,
						readonly,
						singleLine,
						lineNumbers,
						placeholder,
						vars,
						onSubmit: () => onsubmit?.(),
						jsonc: () => jsoncNow(),
						extra
					}),
					EditorView.updateListener.of((u) => {
						if (!u.docChanged) return;
						const text = u.state.doc.toString();
						if (text !== value) {
							value = text;
							onchange?.(text);
						}
					})
				]
			})
		});
		onview?.(view);
	}

	onMount(() => {
		build();
		return () => view?.destroy();
	});

	// Rebuild when the language or mode changes.
	let shape = $derived(`${lang}|${readonly}|${singleLine}|${lineNumbers}|${vars}`);
	let lastShape = '';
	let lastExtra: Extension[] | undefined;
	$effect(() => {
		const s = shape;
		const x = extra;
		if (!view) return;
		if ((lastShape && s !== lastShape) || (lastExtra !== undefined && x !== lastExtra)) build();
		lastShape = s;
		lastExtra = x;
	});

	// Push outside changes (tab switch, URL rewrite from the params table) into the editor.
	$effect(() => {
		const v = value ?? '';
		if (view && v !== view.state.doc.toString()) {
			view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: v } });
		}
	});

	$effect(() => {
		jsonc;
		jsoncNow = () => jsonc;
	});
</script>

<div bind:this={host} class="k-cm {singleLine ? 'k-cm-line' : 'h-full'} {klass}"></div>

<style>
	.k-cm-line :global(.cm-editor) {
		height: auto;
	}
	.k-cm-line :global(.cm-content) {
		padding: 0;
	}
	.k-cm-line :global(.cm-line) {
		padding: 0;
	}
	.k-cm-line :global(.cm-scroller) {
		overflow: hidden;
	}
</style>

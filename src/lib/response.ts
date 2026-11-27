import { api } from './api';
import type { Tab } from './state/workspace.svelte';

const decoder = new TextDecoder('utf-8', { fatal: false });

/** Fetches and decodes the body of the tab's current response once. */
export async function loadBody(tab: Tab): Promise<void> {
	const r = tab.result;
	if (!r || r.bodyText !== undefined || !r.result.body_id) return;
	try {
		const buf = await api.responseBody(r.result.body_id);
		const bytes = new Uint8Array(buf);
		r.bodyBytes = bytes;
		r.bodyText = decoder.decode(bytes);
	} catch {
		r.bodyText = '';
	}
}

export function responseText(tab: Tab): string | null {
	return tab.result?.bodyText ?? null;
}

export type BodyKind = 'json' | 'xml' | 'html' | 'image' | 'pdf' | 'text' | 'binary';

export function bodyKind(contentType: string | null | undefined, bytes?: Uint8Array): BodyKind {
	const ct = (contentType ?? '').toLowerCase();
	if (/[/+]json\b/.test(ct)) return 'json';
	if (/[/+]xml\b/.test(ct)) return 'xml';
	if (ct.includes('text/html')) return 'html';
	if (ct.startsWith('image/')) return 'image';
	if (ct.includes('application/pdf')) return 'pdf';
	if (ct.startsWith('text/') || ct.includes('javascript') || ct.includes('x-www-form-urlencoded')) return 'text';
	if (bytes) {
		const head = decoder.decode(bytes.slice(0, 512)).trimStart();
		if (head.startsWith('{') || head.startsWith('[')) return 'json';
		if (head.startsWith('<?xml')) return 'xml';
		if (/^<!doctype html|^<html/i.test(head)) return 'html';
		// Many NUL bytes means binary.
		let nul = 0;
		for (let i = 0; i < Math.min(bytes.length, 1024); i++) if (bytes[i] === 0) nul++;
		if (nul > 0) return 'binary';
	}
	return 'text';
}

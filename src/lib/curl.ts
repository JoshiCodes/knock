import { errorText } from './api';
import { normalizeRequest } from './request';
import type { Tab } from './state/workspace.svelte';
import type { Request } from './types';
import { invoke } from '@tauri-apps/api/core';
import { toast } from '@joshicodes/cock';

export function looksLikeCurl(text: string): boolean {
	return /^\s*curl(\.exe)?\s/i.test(text);
}

export async function parseCurl(text: string): Promise<Request> {
	return normalizeRequest(await invoke<Request>('import_curl', { text }));
}

/** Pasting a cURL command into the URL bar replaces the whole request. */
export async function onPasteCurl(e: ClipboardEvent, tab: Tab) {
	const text = e.clipboardData?.getData('text/plain') ?? '';
	if (!looksLikeCurl(text) || !tab.draft) return;
	e.preventDefault();
	e.stopPropagation();
	try {
		const parsed = await parseCurl(text);
		const keep = { name: tab.draft.name };
		tab.draft = { ...parsed, ...keep };
		toast.success('Imported cURL command');
	} catch (err) {
		toast.error('Could not parse cURL command', { description: errorText(err) });
	}
}

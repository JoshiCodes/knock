import { invoke } from '@tauri-apps/api/core';
import { toast } from '@joshicodes/cock';
import { errorText } from './api';
import { plain } from './plain.svelte';
import { ws, type Tab } from './state/workspace.svelte';
import type { Request } from './types';

/** Copies the request as a cURL command with variables and auth filled in; secrets stay masked. */
export async function copyAsCurl(tab: Tab | undefined = ws.active) {
	if (!tab?.draft) return;
	try {
		const code = await invoke<string>('code_snippet', {
			args: { col: tab.col, request_id: tab.id, request: plain(tab.draft) as Request, env: ws.env(tab.col) },
			lang: 'curl',
			resolve: true
		});
		await navigator.clipboard.writeText(code);
		toast.success('Copied as cURL', { description: 'Secret values are masked.' });
	} catch (e) {
		toast.error('Could not build the cURL command', { description: errorText(e) });
	}
}

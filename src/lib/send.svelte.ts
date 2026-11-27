import { plain } from '$lib/plain.svelte';
import { api, errorText } from './api';
import { ws, type Tab } from './state/workspace.svelte';
import { dialogs } from './state/dialogs.svelte';
import type { Request } from './types';
import { toast } from '@joshicodes/cock';

const DESTRUCTIVE = new Set(['DELETE', 'PUT']);

export async function sendTab(tab: Tab | undefined = ws.active) {
	if (!tab || tab.kind !== 'request' || !tab.draft) return;
	if (tab.draft.type === 'ws') return; // the WS view connects on its own
	if (tab.sending) return;
	const env = ws.env(tab.col);
	const envEntry = ws.collection(tab.col)?.environments.find((e) => e.id === env);
	const method = (tab.draft.method ?? 'GET').toUpperCase();
	if (envEntry?.protected && DESTRUCTIVE.has(method)) {
		const ok = await dialogs.confirm(
			`${method} against ${envEntry.name}?`,
			`${envEntry.name} is a protected environment. Make sure this is what you want.`,
			`Send ${method}`
		);
		if (!ok) return;
	}
	tab.sending = true;
	tab.error = undefined;
	const request = plain(tab.draft);
	try {
		const result = await api.send({
			col: tab.col,
			request_id: tab.id,
			request,
			env,
			tab: tab.key,
			history_body_limit: Number(localStorage.getItem('knock.historyBodyLimit') ?? 1024 * 1024)
		});
		if (tab.result) tab.previous = tab.result;
		tab.result = { result, at: Date.now() };
		if (result.output.missing.length) {
			toast.warning('Sent with undefined variables', {
				description: result.output.missing.map((m) => `{{${m}}}`).join(', ')
			});
		}
		for (const x of result.output.extracted) {
			if (x.error) toast.warning(`Extract ${x.var}: ${x.error}`);
		}
	} catch (e) {
		const msg = errorText(e);
		if (msg !== 'cancelled') tab.error = msg;
	} finally {
		tab.sending = false;
	}
}

export function cancelTab(tab: Tab | undefined = ws.active) {
	if (tab?.sending) api.cancel(tab.key);
}

/** Promise-based modal dialogs, rendered once by DialogHost. */

import type { HistoryEntry } from '$lib/types';

export type DialogState =
	| { kind: 'confirm'; title: string; body: string; action: string; resolve: (ok: boolean) => void }
	| { kind: 'prompt'; title: string; label: string; value: string; action: string; resolve: (v: string | null) => void }
	| { kind: 'new-collection' }
	| { kind: 'import' }
	| { kind: 'runner'; col: string; folder: string }
	| { kind: 'code'; col: string | null; tabKey: string }
	| { kind: 'save-history'; entry: HistoryEntry }
	| { kind: 'openapi-update'; col: string; source: string | null };

class Dialogs {
	current = $state<DialogState | null>(null);

	confirm(title: string, body = '', action = 'OK'): Promise<boolean> {
		return new Promise((resolve) => {
			this.current = { kind: 'confirm', title, body, action, resolve };
		});
	}

	prompt(title: string, label: string, value = '', action = 'OK'): Promise<string | null> {
		return new Promise((resolve) => {
			this.current = { kind: 'prompt', title, label, value, action, resolve };
		});
	}

	newCollection() {
		this.current = { kind: 'new-collection' };
	}

	importer() {
		this.current = { kind: 'import' };
	}

	runner(col: string, folder: string) {
		this.current = { kind: 'runner', col, folder };
	}

	code(col: string | null, tabKey: string) {
		this.current = { kind: 'code', col, tabKey };
	}

	saveHistory(entry: HistoryEntry) {
		this.current = { kind: 'save-history', entry };
	}

	/** `source` null: the spec the collection was made from. */
	openapiUpdate(col: string, source: string | null = null) {
		this.current = { kind: 'openapi-update', col, source };
	}

	close() {
		const c = this.current;
		this.current = null;
		if (c?.kind === 'confirm') c.resolve(false);
		if (c?.kind === 'prompt') c.resolve(null);
	}
}

export const dialogs = new Dialogs();

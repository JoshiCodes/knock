import { plain } from '$lib/plain.svelte';
import { api } from '$lib/api';
import { redrawVars } from '$lib/editor/cm';
import type { Request, VarInfo } from '$lib/types';

/** Variables visible to the active request, for highlighting, hover and autocomplete. */
class VarsStore {
	map = $state(new Map<string, VarInfo>());
	dynamic = $state<[string, string][]>([]);
	ready = $state(false);
	mask = $state(false);
	#timer: ReturnType<typeof setTimeout> | undefined;
	#seq = 0;

	refresh(col: string | null, requestId: string | null, request: Request | undefined, env: string | null) {
		clearTimeout(this.#timer);
		if (!request) return;
		const seq = ++this.#seq;
		this.#timer = setTimeout(async () => {
			try {
				const res = await api.varsList({ col, request_id: requestId, request: plain(request), env });
				if (seq !== this.#seq) return;
				this.map = new Map(res.vars.map((v) => [v.name, v]));
				this.dynamic = res.dynamic;
				this.ready = true;
				redrawVars();
			} catch {
				this.ready = false;
			}
		}, 120);
	}
}

export const varsStore = new VarsStore();

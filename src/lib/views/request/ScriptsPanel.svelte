<script lang="ts" module>
	import { knockCompletions } from '$lib/editor/knockjs';
	const EXTRA = [knockCompletions];
</script>

<script lang="ts">
	import CodeEditor from '$lib/editor/CodeEditor.svelte';
	import type { Tab } from '$lib/state/workspace.svelte';

	let { tab }: { tab: Tab } = $props();
	let req = $derived(tab.draft!);

	function set(which: 'pre' | 'post', v: string) {
		const s = { ...(req.scripts ?? {}) };
		if (v) s[which] = v;
		else delete s[which];
		req.scripts = Object.keys(s).length ? s : undefined;
	}
</script>

<div class="flex h-full flex-col">
	<div class="flex min-h-0 flex-1 flex-col">
		<div class="flex shrink-0 items-baseline gap-3 border-b border-line px-3 py-1.5">
			<span class="k-label">Before send</span>
			<span class="mono truncate text-[11.5px] text-fg-subtle">knock.request · knock.vars.set(name, value) · knock.env.get(name) · console.log</span>
		</div>
		<div class="min-h-0 flex-1">
			<CodeEditor
				bind:value={() => req.scripts?.pre ?? '', (v) => set('pre', v)}
				lang="javascript"
				vars={false}
				extra={EXTRA}
				placeholder={'knock.request.headers.set("X-Request-Id", String(Date.now()))'}
			/>
		</div>
	</div>
	<div class="flex min-h-0 flex-1 flex-col border-t border-line">
		<div class="flex shrink-0 items-baseline gap-3 border-b border-line px-3 py-1.5">
			<span class="k-label">After response</span>
			<span class="mono truncate text-[11.5px] text-fg-subtle">knock.response.json() · knock.test(name, fn) · knock.assert(cond, msg) · knock.vars.set</span>
		</div>
		<div class="min-h-0 flex-1">
			<CodeEditor
				bind:value={() => req.scripts?.post ?? '', (v) => set('post', v)}
				lang="javascript"
				vars={false}
				extra={EXTRA}
				placeholder={'knock.test("has an id", () => knock.assert(knock.response.json().id))'}
			/>
		</div>
	</div>
	<p class="shrink-0 border-t border-line px-3 py-1.5 text-[11.5px] text-fg-subtle">
		Runs in a sandbox with a 1 s limit: no network, no files. Before send sees the request as written, with <code class="mono">{'{{vars}}'}</code> unresolved.
	</p>
</div>

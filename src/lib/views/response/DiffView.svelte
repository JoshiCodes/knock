<script lang="ts">
	import { parse, serialize } from '$lib/json/ast';
	import type { BodyKind } from '$lib/response';

	let { before, after, kind }: { before: string; after: string; kind: BodyKind } = $props();

	function normalize(t: string): string {
		if (kind !== 'json') return t;
		try {
			return serialize(parse(t), '  ');
		} catch {
			return t;
		}
	}

	type Line = { op: ' ' | '+' | '-'; text: string };

	/** Line diff (Myers would be nicer; LCS is fine up to a few thousand lines). */
	let lines = $derived.by((): Line[] | null => {
		const a = normalize(before).split('\n');
		const b = normalize(after).split('\n');
		if (a.length * b.length > 25_000_000) return null;
		const n = a.length;
		const m = b.length;
		const dp = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
		for (let i = n - 1; i >= 0; i--)
			for (let j = m - 1; j >= 0; j--) dp[i][j] = a[i] === b[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
		const out: Line[] = [];
		let i = 0;
		let j = 0;
		while (i < n && j < m) {
			if (a[i] === b[j]) {
				out.push({ op: ' ', text: a[i] });
				i++;
				j++;
			} else if (dp[i + 1][j] >= dp[i][j + 1]) out.push({ op: '-', text: a[i++] });
			else out.push({ op: '+', text: b[j++] });
		}
		while (i < n) out.push({ op: '-', text: a[i++] });
		while (j < m) out.push({ op: '+', text: b[j++] });
		return out;
	});

	let changes = $derived(lines?.filter((l) => l.op !== ' ').length ?? 0);
</script>

{#if !lines}
	<p class="p-4 text-fg-muted">The bodies are too large to compare here.</p>
{:else}
	<div class="k-scroll mono h-full text-[12.5px]">
		<div class="sticky top-0 border-b border-line bg-panel px-3 py-1 font-sans text-[12px] text-fg-muted">
			{changes ? `${changes} changed lines compared with the previous response` : 'Same body as the previous response'}
		</div>
		{#each lines as l}
			<div class="flex whitespace-pre {l.op === '+' ? 'bg-ok/10' : l.op === '-' ? 'bg-delete/10' : ''}">
				<span class="w-6 shrink-0 select-none text-center {l.op === '+' ? 'text-ok' : l.op === '-' ? 'text-delete' : 'text-fg-subtle'}">{l.op}</span>
				<span class="selectable">{l.text}</span>
			</div>
		{/each}
	</div>
{/if}

<script lang="ts">
	// An OpenAPI source: a file path or a URL, typed or picked.
	import { Button, Input } from '@joshicodes/cock';
	import { open as openDialog } from '@tauri-apps/plugin-dialog';

	let {
		value = $bindable(''),
		root = '',
		onpick,
		...rest
	}: { value?: string; root?: string; onpick?: () => void; id?: string; invalid?: boolean; 'aria-describedby'?: string; onkeydown?: (e: KeyboardEvent) => void } = $props();

	async function pick() {
		const p = await openDialog({ title: 'OpenAPI or Swagger spec', defaultPath: root || undefined, filters: [{ name: 'OpenAPI', extensions: ['json', 'yaml', 'yml'] }] });
		if (typeof p !== 'string') return;
		// Inside the collection the path is stored relative, so the repo stays portable.
		value = root && p.startsWith(root + '/') ? p.slice(root.length + 1) : p;
		onpick?.();
	}
</script>

<div class="flex gap-2">
	<Input {...rest} bind:value class="mono flex-1" placeholder="http://localhost:8080/v3/api-docs" spellcheck="false" />
	<Button variant="outline" onclick={pick}>Choose file…</Button>
</div>

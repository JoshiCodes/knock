<script lang="ts">
	import type { AuthConfig } from '$lib/types';
	import type { Tab } from '$lib/state/workspace.svelte';

	let { cfg, tab }: { cfg: AuthConfig; tab?: Tab } = $props();
	void cfg;
	void tab;
</script>

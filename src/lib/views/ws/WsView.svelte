<script lang="ts">
	import type { Tab } from "$lib/state/workspace.svelte";
	let { tab }: { tab: Tab } = $props();
	void tab;
</script>

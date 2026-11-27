<script lang="ts">
	// The knock mark (DESIGN.md: ring r36 stroke 12, chevron stroke 10), in currentColor.
	// Below 24px the favicon geometry is used so it does not fall apart.
	let { size = 18, class: klass = '' }: { size?: number; class?: string } = $props();
	let small = $derived(size < 24);
</script>

<svg width={size} height={size} viewBox="0 0 100 100" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" class={klass} aria-hidden="true">
	<circle cx="50" cy="50" r="36" stroke-width={small ? 16 : 12} />
	<path d={small ? 'M46 40 L55 50 L46 60' : 'M45 40 L55 50 L45 60'} stroke-width={small ? 15 : 10} />
</svg>

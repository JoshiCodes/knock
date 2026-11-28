<script lang="ts">
	// The mark as a vector-display trace: ring and chevron drawn by the beam,
	// then two waves for the knock. Used while a request is in flight.
	let { size = 72, class: klass = '' }: { size?: number; class?: string } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 100 100" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" class="k-knock {klass}" aria-hidden="true">
	<circle class="wave" cx="50" cy="50" r="42" stroke-width="1.2" />
	<circle class="wave" cx="50" cy="50" r="42" stroke-width="1.2" />
	<circle class="draw" style:--len="264" cx="50" cy="50" r="42" stroke-width="2" />
	<circle class="draw" style:--len="189" cx="50" cy="50" r="30" stroke-width="2" />
	<path class="draw chevron" style:--len="29" d="M45 40 L55 50 L45 60" stroke-width="2.6" />
</svg>

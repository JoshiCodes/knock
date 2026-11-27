<script lang="ts">
	// Small stroke icons drawn on a 16px grid, so they sit on the same baseline
	// as 13px UI text.
	const paths: Record<string, string> = {
		'chevron-right': 'M6 4l4 4-4 4',
		'chevron-down': 'M4 6l4 4 4-4',
		'chevron-up': 'M4 10l4-4 4 4',
		plus: 'M8 3v10M3 8h10',
		x: 'M4 4l8 8M12 4l-8 8',
		minus: 'M3 8h10',
		search: 'M7 12A5 5 0 1 0 7 2a5 5 0 0 0 0 10zM14 14l-3.5-3.5',
		more: 'M3.5 8h.01M8 8h.01M12.5 8h.01',
		folder: 'M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z',
		file: 'M4 2h5l3 3v9H4zM9 2v3h3',
		copy: 'M5.5 5.5h7v7h-7zM3.5 10.5v-7h7',
		trash: 'M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 9h6l.5-9',
		history: 'M2.5 8a5.5 5.5 0 1 0 1.6-3.9M2.5 2.5v2h2M8 5v3l2 1.5',
		settings:
			'M8 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM8 1.5v1.8M8 12.7v1.8M1.5 8h1.8M12.7 8h1.8M3.4 3.4l1.3 1.3M11.3 11.3l1.3 1.3M3.4 12.6l1.3-1.3M11.3 4.7l1.3-1.3',
		eye: 'M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8zM8 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4z',
		'eye-off': 'M2 2l12 12M6.6 6.6a2 2 0 0 0 2.8 2.8M4.2 4.4C2.5 5.6 1.5 8 1.5 8S4 12.5 8 12.5c1.3 0 2.4-.4 3.4-1M7 3.6c.3 0 .7-.1 1-.1 4 0 6.5 4.5 6.5 4.5s-.5 1-1.5 2.1',
		check: 'M3 8.5l3 3 7-7',
		alert: 'M8 2.5l6 11H2zM8 7v3M8 12h.01',
		grip: 'M6 4h.01M10 4h.01M6 8h.01M10 8h.01M6 12h.01M10 12h.01',
		window: 'M3 3h10v10H3z',
		restore: 'M5 3h8v8M3 5h8v8H3z',
		globe: 'M8 14.5a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13zM1.5 8h13M8 1.5c-2 2-2 11 0 13M8 1.5c2 2 2 11 0 13',
		layers: 'M8 2l6 3-6 3-6-3zM2 8l6 3 6-3M2 11l6 3 6-3',
		columns: 'M2.5 3h11v10h-11zM8 3v10',
		rows: 'M2.5 3h11v10h-11zM2.5 8h11',
		key: 'M10 6a3 3 0 1 1-3 3M7 9l-5 5M3.5 12.5l1.5 1.5M5 11l1.5 1.5',
		lock: 'M4 7h8v6.5H4zM5.5 7V5a2.5 2.5 0 0 1 5 0v2',
		link: 'M6.5 9.5l3-3M7 4.5l1-1a2.8 2.8 0 0 1 4 4l-1 1M9 11.5l-1 1a2.8 2.8 0 0 1-4-4l1-1',
		upload: 'M8 11V3M5 6l3-3 3 3M3 13h10',
		download: 'M8 3v8M5 8l3 3 3-3M3 13h10',
		refresh: 'M13.5 8A5.5 5.5 0 1 1 11.9 4.1M13.5 2.5v2.5H11',
		play: 'M5 3l8 5-8 5z',
		stop: 'M4 4h8v8H4z',
		edit: 'M10.5 2.5l3 3L6 13H3v-3z',
		external: 'M9 3h4v4M13 3L7 9M11 9.5V13H3V5h3.5',
		filter: 'M2.5 3h11L9 8.5V13l-2-1V8.5z',
		bolt: 'M9 1.5L3.5 9H8l-1 5.5L12.5 7H8z',
		wrap: 'M2.5 4h11M2.5 8h9a2 2 0 0 1 0 4H9M10.5 10.5 9 12l1.5 1.5M2.5 12h4',
		door: 'M4 14V2.5h8V14M2.5 14h11M9.5 8.5h.01',
		help: 'M8 14.5a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13zM6.2 6.2a1.9 1.9 0 0 1 3.6.8c0 1.3-1.8 1.6-1.8 2.8M8 11.6h.01'
	};

	interface Props {
		name: string;
		size?: number;
		class?: string;
		stroke?: number;
	}
	let { name, size = 14, class: klass = '', stroke = 1.5 }: Props = $props();
</script>

<svg
	width={size}
	height={size}
	viewBox="0 0 16 16"
	fill="none"
	stroke="currentColor"
	stroke-width={stroke}
	stroke-linecap="round"
	stroke-linejoin="round"
	class="shrink-0 {klass}"
	aria-hidden="true"><path d={paths[name] ?? ''} /></svg
>

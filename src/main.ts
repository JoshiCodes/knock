import { mount } from 'svelte';
import './app.css';

try {
	const scale = Number(localStorage.getItem('knock.fontScale') ?? 100);
	if (scale !== 100) document.body.style.zoom = `${scale / 100}`;
} catch {
	/* storage blocked */
}

async function start() {
	// Dev only: run the UI in a plain browser with a fake backend.
	if (import.meta.env.DEV && new URLSearchParams(location.search).has('mock')) {
		await import('./dev/mock');
	}
	const target = document.getElementById('app')!;
	const debugId = new URLSearchParams(location.hash.slice(1)).get('debug');
	if (debugId) {
		const { default: DebugWindow } = await import('./DebugWindow.svelte');
		mount(DebugWindow, { target, props: { id: debugId } });
	} else {
		const { default: App } = await import('./App.svelte');
		mount(App, { target });
	}
}

start();

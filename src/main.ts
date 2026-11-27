import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import DebugWindow from './DebugWindow.svelte';

const debugId = new URLSearchParams(location.hash.slice(1)).get('debug');
const target = document.getElementById('app')!;
const app = debugId ? mount(DebugWindow, { target, props: { id: debugId } }) : mount(App, { target });

export default app;

try {
	const scale = Number(localStorage.getItem('knock.fontScale') ?? 100);
	if (scale !== 100) document.body.style.zoom = `${scale / 100}`;
} catch {
	/* storage blocked */
}

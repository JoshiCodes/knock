import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';

const app = mount(App, { target: document.getElementById('app')! });

export default app;

try {
	const scale = Number(localStorage.getItem('knock.fontScale') ?? 100);
	if (scale !== 100) document.body.style.zoom = `${scale / 100}`;
} catch {
	/* storage blocked */
}

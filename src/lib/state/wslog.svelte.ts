import { listen } from '@tauri-apps/api/event';
import type { AuthDebug } from '$lib/types';

export interface WsEvent {
	tab: string;
	at: number;
	kind: 'open' | 'text' | 'binary' | 'ping' | 'pong' | 'close' | 'error' | 'status';
	dir: 'in' | 'out' | 'sys';
	data: string;
	size: number;
	id: number;
}

export interface Handshake {
	url: string;
	status: number;
	request_headers: [string, string][];
	response_headers: [string, string][];
	protocol: string | null;
	ms: number;
}

const MAX = 5000;
let seq = 0;

class WsLogs {
	events = $state<Record<string, WsEvent[]>>({});
	connected = $state<Record<string, boolean>>({});
	connecting = $state<Record<string, boolean>>({});
	handshake = $state<Record<string, { hs: Handshake; auth: AuthDebug }>>({});
	authFailure = $state<Record<string, AuthDebug>>({});

	constructor() {
		listen<Omit<WsEvent, 'id'>>('ws-event', (e) => {
			const ev = { ...e.payload, id: ++seq };
			const list = (this.events[ev.tab] ??= []);
			list.push(ev);
			if (list.length > MAX) list.splice(0, list.length - MAX);
			if (ev.kind === 'open') {
				this.connected[ev.tab] = true;
				this.connecting[ev.tab] = false;
			}
			if (ev.kind === 'error' || (ev.kind === 'status' && ev.data === 'disconnected') || (ev.kind === 'close' && ev.dir !== 'out')) {
				this.connected[ev.tab] = false;
				if (ev.kind !== 'close' || ev.data === 'closed') this.connecting[ev.tab] = false;
			}
			if (ev.kind === 'status' && ev.data.startsWith('reconnecting')) this.connecting[ev.tab] = true;
			if (ev.kind === 'error') this.connecting[ev.tab] = false;
		});
		listen<[string, Handshake, AuthDebug]>('ws-handshake', (e) => {
			const [tab, hs, auth] = e.payload;
			this.handshake[tab] = { hs, auth };
			delete this.authFailure[tab];
		});
		listen<[string, AuthDebug]>('ws-auth', (e) => {
			this.authFailure[e.payload[0]] = e.payload[1];
		});
	}

	clear(tab: string) {
		this.events[tab] = [];
	}
}

export const wsLogs = new WsLogs();

import { invoke } from '@tauri-apps/api/core';
import { isPermissionGranted, requestPermission, sendNotification } from '@tauri-apps/plugin-notification';
import { errorText } from '$lib/api';

export interface Release {
	version: string;
	url: string;
	notes: string;
	published_at: string;
	newer: boolean;
}

const DAY = 24 * 60 * 60 * 1000;

function get(key: string): string | null {
	try {
		return localStorage.getItem(key);
	} catch {
		return null;
	}
}
function set(key: string, value: string) {
	try {
		localStorage.setItem(key, value);
	} catch {
		/* storage blocked */
	}
}

/**
 * Update notices. Off until the user says yes (no update pings without
 * opt-in); then at most one request to GitHub per day.
 */
class Updates {
	/** 'on', 'off', or null while the user has not been asked. */
	mode = $state<string | null>(get('knock.updates'));
	available = $state<Release | null>(null);
	checking = $state(false);
	lastError = $state<string | null>(null);
	askNow = $state(false);

	start() {
		if (this.mode === null) {
			// Ask once, a moment after start, not in the user's face.
			setTimeout(() => (this.askNow = true), 6000);
			return;
		}
		if (this.mode === 'on' && Date.now() - Number(get('knock.updates.last') ?? 0) > DAY) this.check(false);
	}

	choose(on: boolean) {
		this.mode = on ? 'on' : 'off';
		set('knock.updates', this.mode);
		this.askNow = false;
		if (on) this.check(false);
	}

	async check(manual: boolean): Promise<Release | null> {
		this.checking = true;
		this.lastError = null;
		try {
			const r = await invoke<Release>('update_check');
			set('knock.updates.last', String(Date.now()));
			const skipped = get('knock.updates.skip');
			if (r.newer && (manual || skipped !== r.version)) {
				this.available = r;
				if (!manual) await this.notify(r);
			}
			return r;
		} catch (e) {
			this.lastError = errorText(e);
			return null;
		} finally {
			this.checking = false;
		}
	}

	skip() {
		if (this.available) set('knock.updates.skip', this.available.version);
		this.available = null;
	}

	/** One desktop notification per version. */
	private async notify(r: Release) {
		if (get('knock.updates.notified') === r.version) return;
		try {
			let ok = await isPermissionGranted();
			if (!ok) ok = (await requestPermission()) === 'granted';
			if (ok) sendNotification({ title: `knock ${r.version} is available`, body: 'Open knock for the download and what changed.' });
			set('knock.updates.notified', r.version);
		} catch {
			/* notifications unavailable; the in-app notice is enough */
		}
	}
}

export const updates = new Updates();

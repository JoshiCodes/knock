import { theme } from '@joshicodes/cock';

/** 'standard' is the regular light/dark UI; the others are monochrome phosphor themes. */
export type Style = 'standard' | 'green' | 'amber';
/** How much of the tube shows: scanlines only, or also glow, vignette and the rolling band. */
export type Tube = 'off' | 'soft' | 'full';

const STYLE_KEY = 'knock.style';
const TUBE_KEY = 'knock.tube';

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

function pick<T extends string>(v: string | null, allowed: T[], fallback: T): T {
	return allowed.includes(v as T) ? (v as T) : fallback;
}

class Look {
	style = $state<Style>(pick(get(STYLE_KEY), ['standard', 'green', 'amber'], 'standard'));
	tube = $state<Tube>(pick(get(TUBE_KEY), ['off', 'soft', 'full'], 'soft'));

	get phosphor() {
		return this.style !== 'standard';
	}

	setStyle(s: Style) {
		this.style = s;
		set(STYLE_KEY, s);
		// Phosphor only exists on a dark tube.
		if (s !== 'standard') theme.mode = 'dark';
		this.apply();
	}

	setTube(t: Tube) {
		this.tube = t;
		set(TUBE_KEY, t);
		this.apply();
	}

	/** Mirrors the choice onto <html>; index.html does the same before first paint. */
	apply() {
		const root = document.documentElement;
		if (this.phosphor) {
			root.dataset.phosphor = this.style;
			root.dataset.tube = this.tube;
		} else {
			delete root.dataset.phosphor;
			delete root.dataset.tube;
		}
	}
}

export const look = new Look();

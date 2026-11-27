import { onOpenUrl } from '@tauri-apps/plugin-deep-link';
import { invoke } from '@tauri-apps/api/core';

/** knock://callback?... from an OAuth provider goes to the waiting flow. */
export function onDeepLink(): Promise<(() => void) | undefined> {
	return onOpenUrl((urls) => {
		for (const url of urls) invoke('oauth_deep_link', { url }).catch(() => {});
	}).catch(() => undefined);
}

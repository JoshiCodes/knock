import { openUrl } from '@tauri-apps/plugin-opener';



export function openDocs(page = 'introduction') {
	openUrl(`https://docs.joshicodes.de/b/knock/${page}`).catch(() => {});
}

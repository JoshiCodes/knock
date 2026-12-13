import { save as saveDialog } from '@tauri-apps/plugin-dialog';
import { toast } from '@joshicodes/cock';
import { api, errorText } from '$lib/api';

/** Saves the collection (folder null) or a folder as OpenAPI. A `.json` name writes JSON. */
export async function exportOpenapi(col: string, folder: string | null, name: string) {
	const path = await saveDialog({
		defaultPath: `${name}.openapi.yaml`,
		filters: [{ name: 'OpenAPI', extensions: ['yaml', 'yml', 'json'] }]
	});
	if (!path) return;
	try {
		const warnings = await api.exportOpenapi(col, folder, path);
		if (!warnings.length) {
			toast.success('Exported', { description: 'Secrets stay as {{secret.…}} placeholders.' });
			return;
		}
		const shown = warnings.slice(0, 5);
		if (warnings.length > shown.length) shown.push(`and ${warnings.length - shown.length} more`);
		toast.warning(`Exported with ${warnings.length} ${warnings.length === 1 ? 'note' : 'notes'}`, {
			description: shown.join('\n')
		});
	} catch (e) {
		toast.error('Export failed', { description: errorText(e) });
	}
}

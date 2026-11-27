/** Cross-component UI signals (shortcuts that open things elsewhere). */
class Ui {
	envMenuRequest = $state(0);
	focusUrlRequest = $state(0);
	sidebarFilterRequest = $state(0);
	toggleJsonModeRequest = $state(0);
	sendRequest = $state(0);
	/** Inline rename target in the sidebar: `${col}:${id}`. */
	renaming = $state<string | null>(null);
	/** Sidebar should expand to and select `${col}:${id}`. */
	revealRequest = $state<string | null>(null);
}

export const ui = new Ui();

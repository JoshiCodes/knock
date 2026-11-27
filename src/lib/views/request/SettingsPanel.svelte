<script lang="ts">
	import { Switch, NumberInput } from '@joshicodes/cock';
	import type { RequestSettings } from '$lib/types';

	let { settings = $bindable() }: { settings: RequestSettings } = $props();
</script>

<div class="flex max-w-xl flex-col gap-4 p-4">
	<div class="flex items-center gap-4">
		<div class="flex-1">
			<div class="text-fg">Timeout</div>
			<div class="text-[12px] text-fg-subtle">Whole request, including redirects</div>
		</div>
		<NumberInput size="sm" class="w-36" unit="ms" min={1} step={1000} bind:value={() => settings.timeout_ms, (v) => (settings.timeout_ms = v ?? 30000)} />
	</div>
	<div class="flex items-center gap-4">
		<div class="flex-1">
			<div class="text-fg">Follow redirects</div>
			<div class="text-[12px] text-fg-subtle">Every hop is listed in the Timeline tab</div>
		</div>
		<Switch bind:checked={settings.follow_redirects} aria-label="Follow redirects" />
	</div>
	{#if settings.follow_redirects}
		<div class="flex items-center gap-4">
			<div class="flex-1 text-fg">Maximum redirects</div>
			<NumberInput size="sm" class="w-36" min={0} max={50} bind:value={() => settings.max_redirects, (v) => (settings.max_redirects = v ?? 10)} />
		</div>
	{/if}
	<div class="flex items-center gap-4">
		<div class="flex-1">
			<div class="{settings.verify_tls ? 'text-fg' : 'text-delete'}">Verify TLS certificates</div>
			<div class="text-[12px] text-fg-subtle">Turn off only for local servers with self-signed certificates</div>
		</div>
		<Switch bind:checked={settings.verify_tls} aria-label="Verify TLS" />
	</div>
	<div class="flex items-center gap-4">
		<div class="flex-1 text-fg">HTTP version</div>
		<select class="k-field !w-36 !border-line !bg-input !font-sans" bind:value={settings.http_version}>
			<option value="auto">Automatic</option>
			<option value="1.1">HTTP/1.1</option>
			<option value="2">HTTP/2 only</option>
		</select>
	</div>
	<div class="flex items-center gap-4">
		<div class="flex-1">
			<div class="text-fg">Use cookie jar</div>
			<div class="text-[12px] text-fg-subtle">Send and store cookies for this collection</div>
		</div>
		<Switch bind:checked={settings.cookies} aria-label="Cookies" />
	</div>
	<div class="flex items-center gap-4">
		<div class="flex-1">
			<div class="text-fg">Retry once after 401</div>
			<div class="text-[12px] text-fg-subtle">With OAuth: refresh the token and send again</div>
		</div>
		<Switch bind:checked={settings.retry_on_401} aria-label="Retry on 401" />
	</div>
</div>

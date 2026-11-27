<script lang="ts">
	import {
		getNamedType,
		isObjectType,
		isInterfaceType,
		isInputObjectType,
		isEnumType,
		isScalarType,
		type GraphQLField,
		type GraphQLNamedType,
		type GraphQLSchema,
		type GraphQLType
	} from 'graphql';
	import Icon from '$lib/ui/Icon.svelte';

	let { schema, oninsert }: { schema: GraphQLSchema; oninsert: (query: string) => void } = $props();

	let stack = $state<string[]>([]);
	let filter = $state('');

	let roots = $derived(
		[schema.getQueryType(), schema.getMutationType(), schema.getSubscriptionType()].filter((t) => !!t) as GraphQLNamedType[]
	);
	let current = $derived(stack.length ? schema.getType(stack.at(-1)!) : null);

	function fieldsOf(t: GraphQLNamedType | null | undefined): GraphQLField<unknown, unknown>[] {
		if (!t) return [];
		if (isObjectType(t) || isInterfaceType(t)) return Object.values(t.getFields());
		return [];
	}

	function typeLabel(t: GraphQLType): string {
		return t.toString();
	}

	/** A query that selects the field and its scalar children, one level deep. */
	function skeleton(root: GraphQLNamedType, f: GraphQLField<unknown, unknown>): string {
		const op = root === schema.getMutationType() ? 'mutation' : root === schema.getSubscriptionType() ? 'subscription' : 'query';
		const args = f.args.length ? `(${f.args.map((a) => `${a.name}: $${a.name}`).join(', ')})` : '';
		const vars = f.args.length ? `(${f.args.map((a) => `$${a.name}: ${a.type}`).join(', ')})` : '';
		const named = getNamedType(f.type);
		const sub = fieldsOf(named)
			.filter((x) => isScalarType(getNamedType(x.type)) || isEnumType(getNamedType(x.type)))
			.slice(0, 12)
			.map((x) => `    ${x.name}`)
			.join('\n');
		const name = f.name.charAt(0).toUpperCase() + f.name.slice(1);
		return `${op} ${name}${vars} {\n  ${f.name}${args}${sub ? ` {\n${sub}\n  }` : ''}\n}\n`;
	}

	function inputFields(t: GraphQLNamedType | null | undefined) {
		return t && isInputObjectType(t) ? Object.values(t.getFields()) : [];
	}
</script>

<div class="flex h-full flex-col">
	<div class="flex h-8 shrink-0 items-center gap-1 border-b border-line px-2">
		{#if stack.length}
			<button class="grid size-6 place-items-center text-fg-muted hover:text-fg" onclick={() => stack.pop()} aria-label="Back"><Icon name="chevron-right" class="rotate-180" size={12} /></button>
			<span class="mono truncate text-strong">{stack.at(-1)}</span>
		{:else}
			<span class="k-label">Schema</span>
		{/if}
	</div>
	<div class="shrink-0 px-2 py-1.5">
		<input class="k-field !border-line !bg-input !font-sans" placeholder="Filter fields" bind:value={filter} />
	</div>
	<div class="k-scroll min-h-0 flex-1 px-1 pb-3 text-[12px]">
		{#if !current}
			{#each roots as root}
				<div class="k-label px-2 pb-1 pt-3">{root.name}</div>
				{#each fieldsOf(root).filter((f) => f.name.toLowerCase().includes(filter.toLowerCase())) as f}
					<div class="group flex items-baseline gap-1 rounded px-2 py-1 hover:bg-hover/50">
						<button class="mono min-w-0 flex-1 truncate text-left text-get hover:underline" onclick={() => stack.push(getNamedType(f.type).name)} title={f.description ?? ''}>
							{f.name}<span class="text-fg-subtle">: {typeLabel(f.type)}</span>
						</button>
						<button class="shrink-0 text-[11px] text-accent opacity-0 group-hover:opacity-100" onclick={() => oninsert(skeleton(root, f))}>use</button>
					</div>
				{/each}
			{/each}
		{:else}
			{#if current.description}<p class="px-2 py-2 text-fg-muted">{current.description}</p>{/if}
			{#each fieldsOf(current).filter((f) => f.name.toLowerCase().includes(filter.toLowerCase())) as f}
				<button class="mono flex w-full items-baseline gap-1 rounded px-2 py-1 text-left hover:bg-hover/50" onclick={() => stack.push(getNamedType(f.type).name)} title={f.description ?? ''}>
					<span class="text-get">{f.name}</span>
					{#if f.args.length}<span class="text-fg-subtle">({f.args.map((a) => a.name).join(', ')})</span>{/if}
					<span class="truncate text-fg-subtle">: {typeLabel(f.type)}</span>
				</button>
			{/each}
			{#each inputFields(current) as f}
				<div class="mono px-2 py-1"><span class="text-post">{f.name}</span><span class="text-fg-subtle">: {typeLabel(f.type)}</span></div>
			{/each}
			{#if isEnumType(current)}
				{#each current.getValues() as v}<div class="mono px-2 py-1 text-put">{v.name}</div>{/each}
			{/if}
			{#if isScalarType(current)}<p class="px-2 py-2 text-fg-muted">Scalar</p>{/if}
		{/if}
	</div>
</div>

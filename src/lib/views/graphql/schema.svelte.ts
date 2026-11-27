import { plain } from '$lib/plain.svelte';
import { buildClientSchema, getIntrospectionQuery, type GraphQLSchema, type IntrospectionQuery } from 'graphql';
import { graphql } from 'cm6-graphql';
import type { Extension } from '@codemirror/state';
import { api, errorText } from '$lib/api';
import { ws, type Tab } from '$lib/state/workspace.svelte';
import type { Request } from '$lib/types';

interface Entry {
	loading: boolean;
	error?: string;
	schema?: GraphQLSchema;
	extensions: Extension[];
}

const noSchema = [graphql()];

class GqlSchemas {
	byUrl = $state<Record<string, Entry>>({});

	forUrl(url: string): Entry {
		const e = this.byUrl[url];
		if (e) return e;
		// Cached introspection from an earlier session.
		const entry: Entry = { loading: false, extensions: noSchema };
		this.byUrl[url] = entry;
		api.settingGet(`gql:${url}`).then((cached) => {
			if (!cached) return;
			try {
				this.set(url, buildClientSchema(JSON.parse(cached) as IntrospectionQuery));
			} catch {
				/* stale or broken cache; fetch again on demand */
			}
		});
		return this.byUrl[url];
	}

	private set(url: string, schema: GraphQLSchema) {
		this.byUrl[url] = { loading: false, schema, extensions: [graphql(schema)] };
	}

	async introspect(tab: Tab) {
		if (!tab.draft) return;
		const url = tab.draft.url;
		this.byUrl[url] = { ...(this.byUrl[url] ?? { extensions: noSchema }), loading: true, error: undefined };
		const req = plain(tab.draft);
		req.graphql = { query: getIntrospectionQuery(), variables: '' };
		req.assert = [];
		req.extract = [];
		try {
			const res = await api.send({
				col: tab.col,
				request_id: tab.id,
				request: req,
				env: ws.env(tab.col),
				tab: `introspect:${tab.key}`,
				history_body_limit: 0
			});
			const out = res.output;
			if (out.error) throw new Error(out.error);
			if (!res.body_id) throw new Error('empty response');
			const text = new TextDecoder().decode(await api.responseBody(res.body_id));
			const json = JSON.parse(text);
			if (!json.data) throw new Error(json.errors?.[0]?.message ?? `HTTP ${out.response?.status}: no data`);
			this.set(url, buildClientSchema(json.data));
			api.settingSet(`gql:${url}`, JSON.stringify(json.data));
		} catch (e) {
			this.byUrl[url] = { ...(this.byUrl[url] ?? { extensions: noSchema }), loading: false, error: `Introspection failed: ${errorText(e)}` };
		}
	}
}

export const gql = new GqlSchemas();

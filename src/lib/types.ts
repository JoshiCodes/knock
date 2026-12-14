// Mirrors the Rust model in crates/knock-core/src/model.rs. Unknown keys are
// carried along untouched, so objects are spread, never rebuilt field by field.

export type Json = null | boolean | number | string | Json[] | { [k: string]: Json };

export interface KeyValue {
	name: string;
	value: string;
	enabled?: boolean;
	description?: string;
	[extra: string]: unknown;
}

export type RequestKind = 'http' | 'graphql' | 'ws';
export type BodyType = 'none' | 'json' | 'raw' | 'form' | 'multipart' | 'binary';

export interface MultipartPart {
	name: string;
	value?: string;
	file?: string;
	content_type?: string;
	enabled?: boolean;
}

export interface Body {
	type: BodyType;
	content?: string;
	content_type?: string;
	jsonc?: boolean;
	form?: KeyValue[];
	multipart?: MultipartPart[];
	file?: string;
}

export interface AuthConfig {
	type: string;
	[field: string]: Json | undefined;
}
export type Auth = 'inherit' | 'none' | AuthConfig;

export interface ExtractRule {
	var: string;
	from: 'json' | 'header' | 'cookie' | 'regex' | 'status';
	path: string;
	enabled?: boolean;
	persist?: boolean;
}

export type AssertTarget = 'status' | 'header' | 'time' | 'json' | 'size' | 'body';
export interface AssertRule {
	on: AssertTarget;
	path?: string;
	equals?: Json;
	not_equals?: Json;
	contains?: Json;
	exists?: boolean;
	type?: string;
	matches?: string;
	gt?: number;
	lt?: number;
	enabled?: boolean;
}

export interface RequestSettings {
	timeout_ms: number;
	follow_redirects: boolean;
	max_redirects: number;
	verify_tls: boolean;
	http_version: 'auto' | '1.1' | '2';
	cookies: boolean;
	retry_on_401: boolean;
}

export interface GraphqlSpec {
	query: string;
	variables?: string;
	operation_name?: string;
}

export interface WsSavedMessage {
	name: string;
	format: 'text' | 'json' | 'hex';
	content: string;
}

export interface WsSpec {
	subprotocols?: string[];
	messages?: WsSavedMessage[];
	auto_reconnect?: boolean;
}

export interface Request {
	name: string;
	type: RequestKind;
	method?: string;
	url: string;
	params?: { query: KeyValue[]; path: Record<string, string> };
	headers?: KeyValue[];
	auth: Auth;
	body?: Body;
	graphql?: GraphqlSpec;
	ws?: WsSpec;
	vars?: Record<string, string>;
	extract?: ExtractRule[];
	assert?: AssertRule[];
	scripts?: Scripts;
	settings?: RequestSettings;
	schema?: Json;
	docs?: string;
	[extra: string]: unknown;
}

/** JavaScript run before sending and after the response. */
export interface Scripts {
	pre?: string;
	post?: string;
	[extra: string]: unknown;
}

export interface RequestHead {
	node: 'request';
	id: string;
	name: string;
	type: RequestKind;
	method?: string;
}
export interface FolderNode {
	node?: 'folder';
	id: string;
	name: string;
	children: TreeNode[];
}
export type TreeNode = RequestHead | (FolderNode & { node: 'folder' });

export interface EnvEntry {
	id: string;
	name: string;
	color?: string | null;
	protected: boolean;
}

export interface CollectionView {
	id: string;
	root: string;
	name: string;
	tree: FolderNode;
	environments: EnvEntry[];
	problems: { path: string; message: string }[];
}

export interface FolderMeta {
	name?: string;
	order?: string[];
	auth?: Auth;
	headers?: KeyValue[];
	vars?: Record<string, string>;
	cookies?: 'own' | 'off';
	[extra: string]: unknown;
}

export interface ProxySettings {
	mode: 'system' | 'none' | 'custom';
	url?: string;
	no_proxy?: string;
}
export interface ClientCert {
	host: string;
	cert?: string;
	key?: string;
	pkcs12?: string;
	passphrase?: string;
}
export interface Manifest {
	version: number;
	name: string;
	id: string;
	auth?: Auth;
	headers?: KeyValue[];
	vars?: Record<string, string>;
	order?: string[];
	settings?: {
		proxy?: ProxySettings;
		ca_bundle?: string;
		client_certs?: ClientCert[];
		cookies?: boolean;
	};
	[extra: string]: unknown;
}

export type EnvVarValue = string | { value?: string; secret?: boolean; description?: string };
export interface Environment {
	name?: string;
	color?: string;
	protected?: boolean;
	vars: Record<string, EnvVarValue>;
	[extra: string]: unknown;
}

export type Scope =
	| 'runtime'
	| 'request'
	| 'folder'
	| 'environment'
	| 'collection'
	| 'global'
	| 'secret'
	| 'dynamic'
	| 'oauth';

export interface VarInfo {
	name: string;
	value: string | null;
	scope: Scope | null;
	source: string | null;
	secret: boolean;
	problem: string | null;
}

// ---------------------------------------------------------------- results

export interface Timings {
	ttfb_ms: number;
	download_ms: number;
	total_ms: number;
	redirect_ms: number;
}
export interface Hop {
	method: string;
	url: string;
	status: number;
	location: string;
	headers: [string, string][];
	ms: number;
}
export interface CookieInfo {
	name: string;
	value: string;
	domain: string;
	path: string;
	expires: string | null;
	secure: boolean;
	http_only: boolean;
	same_site: string | null;
}
export interface Response {
	status: number;
	status_text: string;
	http_version: string;
	url: string;
	headers: [string, string][];
	cookies: CookieInfo[];
	size: number;
	header_size: number;
	content_type: string | null;
	timings: Timings;
	redirects: Hop[];
	remote_addr: string | null;
	body_file: string | null;
}

export type StepStatus = 'ok' | 'error' | 'skipped' | 'pending' | 'warning';
export interface Exchange {
	method: string;
	url: string;
	request_headers: [string, string][];
	request_body: string;
	status: number | null;
	response_headers: [string, string][];
	response_body: string;
	curl: string;
}
export interface Step {
	id: string;
	title: string;
	status: StepStatus;
	at: string;
	duration_ms: number;
	summary: string;
	hint: string | null;
	exchange: Exchange | null;
	data: Json;
}
export interface AuthDebug {
	kind: string;
	origin: string | null;
	source: string | null;
	steps: Step[];
	sent: { location: string; name: string; value: string }[];
	warnings: string[];
	flow_id: string | null;
}
export interface SentRequest {
	method: string;
	url: string;
	headers: [string, string][];
	body: string;
}
export interface AssertResult {
	index: number;
	label: string;
	passed: boolean;
	expected: string;
	actual: string;
	/** A knock.test from a script; actual holds the error. */
	script?: boolean;
}
export interface ScriptLog {
	phase: 'pre' | 'post';
	level: 'log' | 'info' | 'warn' | 'error';
	message: string;
}
export interface Extracted {
	var: string;
	value: string | null;
	persist: boolean;
	error: string | null;
}
export interface RunOutput {
	request: SentRequest | null;
	response: Response | null;
	auth: AuthDebug;
	asserts: AssertResult[];
	extracted: Extracted[];
	error: string | null;
	missing: string[];
	retried: boolean;
	jar?: string | null;
	logs?: ScriptLog[];
}
export interface SendResult {
	output: RunOutput;
	body_id: string | null;
	history_id: number | null;
	body_file: string | null;
}
export interface Preview {
	request: SentRequest | null;
	auth: AuthDebug;
	missing: string[];
	error: string | null;
}

export interface HistoryEntry {
	id: number;
	at: string;
	collection: string;
	request_id: string | null;
	name: string;
	method: string;
	url: string;
	status: number | null;
	duration_ms: number | null;
	size: number | null;
	error: string | null;
	has_body: boolean;
}

export interface ImportReport {
	collection_root: string;
	requests: number;
	folders: number;
	environments: string[];
	scripts_skipped: number;
	warnings: string[];
}

export interface OpenapiInfo {
	source: string | null;
	version: string | null;
	title: string | null;
}

export interface OpenapiOp {
	id: string | null;
	name: string;
	method: string;
	path: string;
	folder: string;
	changes: string[];
}

export interface OpenapiPlan {
	source: string;
	from_version: string | null;
	to_version: string | null;
	added: OpenapiOp[];
	updated: OpenapiOp[];
	removed: OpenapiOp[];
	unchanged: number;
	environments: string[];
	warnings: string[];
}

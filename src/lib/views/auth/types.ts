import type { AuthConfig, Json } from '$lib/types';

export interface Field {
	key: string;
	label: string;
	kind?: 'text' | 'select' | 'bool' | 'textarea';
	secret?: boolean;
	placeholder?: string;
	help?: string;
	default?: Json;
	options?: { value: string; label: string }[];
	when?: (c: AuthConfig) => boolean;
}

export const AUTH_TYPES = [
	{ id: 'basic', label: 'Basic' },
	{ id: 'bearer', label: 'Bearer token' },
	{ id: 'apikey', label: 'API key' },
	{ id: 'oauth2', label: 'OAuth 2.0' },
	{ id: 'oidc', label: 'OpenID Connect' },
	{ id: 'digest', label: 'Digest' },
	{ id: 'jwt', label: 'JWT (self-signed)' },
	{ id: 'awsv4', label: 'AWS Signature v4' },
	{ id: 'oauth1', label: 'OAuth 1.0a' }
];

const opt = (...v: string[]) => v.map((x) => ({ value: x, label: x }));

export function authFields(type: string): Field[] {
	switch (type) {
		case 'basic':
			return [
				{ key: 'username', label: 'Username' },
				{ key: 'password', label: 'Password', secret: true, placeholder: '{{secret.password}}' }
			];
		case 'bearer':
			return [
				{ key: 'token', label: 'Token', secret: true, placeholder: '{{secret.token}}' },
				{ key: 'prefix', label: 'Prefix', placeholder: 'Bearer', help: 'Sent as "<prefix> <token>". Empty sends the token alone.' }
			];
		case 'apikey':
			return [
				{ key: 'key', label: 'Name', placeholder: 'X-API-Key' },
				{ key: 'value', label: 'Value', secret: true, placeholder: '{{secret.apiKey}}' },
				{ key: 'in', label: 'Send in', kind: 'select', default: 'header', options: [
					{ value: 'header', label: 'Header' },
					{ value: 'query', label: 'Query parameter' },
					{ value: 'cookie', label: 'Cookie' }
				] }
			];
		case 'digest':
			return [
				{ key: 'username', label: 'Username' },
				{ key: 'password', label: 'Password', secret: true, placeholder: '{{secret.password}}' },
				{ key: 'algorithm', label: 'Algorithm', kind: 'select', default: 'auto', options: [
					{ value: 'auto', label: 'From server challenge' },
					...opt('MD5', 'MD5-sess', 'SHA-256', 'SHA-256-sess')
				] }
			];
		case 'jwt':
			return [
				{ key: 'algorithm', label: 'Algorithm', kind: 'select', default: 'HS256', options: opt('HS256', 'HS384', 'HS512', 'RS256', 'RS384', 'RS512', 'ES256', 'ES384', 'EdDSA') },
				{ key: 'secret', label: 'Secret', secret: true, placeholder: '{{secret.jwtSecret}}', when: (c) => String(c.algorithm ?? 'HS256').startsWith('HS') },
				{ key: 'private_key', label: 'Private key', placeholder: 'path/to/key.pem or {{secret.jwtKey}}', help: 'PEM file relative to the collection, or a variable holding the PEM', when: (c) => !String(c.algorithm ?? 'HS256').startsWith('HS') },
				{ key: 'claims', label: 'Claims', kind: 'textarea', placeholder: '{\n  "sub": "{{userId}}",\n  "aud": "api"\n}', help: 'JSON. iat and exp are added unless set here.' },
				{ key: 'header', label: 'Extra header', kind: 'textarea', placeholder: '{ "kid": "key-1" }' },
				{ key: 'expires_in', label: 'Lifetime', placeholder: '300', help: 'Seconds until exp' },
				{ key: 'prefix', label: 'Prefix', placeholder: 'Bearer' }
			];
		case 'awsv4':
			return [
				{ key: 'access_key', label: 'Access key', placeholder: '{{awsAccessKey}}' },
				{ key: 'secret_key', label: 'Secret key', secret: true, placeholder: '{{secret.awsSecretKey}}' },
				{ key: 'session_token', label: 'Session token', secret: true },
				{ key: 'region', label: 'Region', placeholder: 'eu-central-1' },
				{ key: 'service', label: 'Service', placeholder: 'execute-api' },
				{ key: 'sign_in', label: 'Signature in', kind: 'select', default: 'header', options: [
					{ value: 'header', label: 'Authorization header' },
					{ value: 'query', label: 'Query string (presigned)' }
				] }
			];
		case 'oauth1':
			return [
				{ key: 'consumer_key', label: 'Consumer key' },
				{ key: 'consumer_secret', label: 'Consumer secret', secret: true },
				{ key: 'token', label: 'Token' },
				{ key: 'token_secret', label: 'Token secret', secret: true },
				{ key: 'signature_method', label: 'Signature', kind: 'select', default: 'HMAC-SHA1', options: opt('HMAC-SHA1', 'HMAC-SHA256', 'RSA-SHA1', 'RSA-SHA256', 'PLAINTEXT') },
				{ key: 'private_key', label: 'Private key', placeholder: 'path/to/key.pem', when: (c) => String(c.signature_method ?? '').startsWith('RSA') },
				{ key: 'realm', label: 'Realm' },
				{ key: 'callback', label: 'Callback' },
				{ key: 'verifier', label: 'Verifier' },
				{ key: 'add_to', label: 'Parameters in', kind: 'select', default: 'header', options: [
					{ value: 'header', label: 'Authorization header' },
					{ value: 'query', label: 'Query string' },
					{ value: 'body', label: 'Form body' }
				] },
				{ key: 'include_body_hash', label: 'Body hash', kind: 'bool', help: 'Add oauth_body_hash for non-form bodies' }
			];
		default:
			return [];
	}
}

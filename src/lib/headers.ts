export const HEADER_NAMES = [
	'Accept',
	'Accept-Encoding',
	'Accept-Language',
	'Authorization',
	'Cache-Control',
	'Connection',
	'Content-Encoding',
	'Content-Type',
	'Cookie',
	'DNT',
	'Forwarded',
	'Host',
	'If-Match',
	'If-Modified-Since',
	'If-None-Match',
	'Origin',
	'Pragma',
	'Prefer',
	'Range',
	'Referer',
	'User-Agent',
	'X-API-Key',
	'X-Correlation-ID',
	'X-Forwarded-For',
	'X-Forwarded-Host',
	'X-Forwarded-Proto',
	'X-Request-ID',
	'X-Requested-With'
];

const MIME = [
	'application/json',
	'application/xml',
	'application/x-www-form-urlencoded',
	'multipart/form-data',
	'text/plain',
	'text/html',
	'text/csv',
	'application/octet-stream',
	'application/graphql-response+json',
	'application/problem+json',
	'*/*'
];

export function headerValues(name: string): string[] {
	switch (name.toLowerCase()) {
		case 'accept':
		case 'content-type':
			return MIME;
		case 'accept-encoding':
			return ['gzip, deflate, br, zstd', 'gzip', 'identity'];
		case 'cache-control':
			return ['no-cache', 'no-store', 'max-age=0', 'must-revalidate'];
		case 'connection':
			return ['keep-alive', 'close'];
		case 'authorization':
			return ['Bearer {{token}}', 'Basic '];
		case 'prefer':
			return ['return=minimal', 'return=representation', 'respond-async'];
		case 'accept-language':
			return ['en-US,en;q=0.9', 'de-DE,de;q=0.9'];
		default:
			return [];
	}
}

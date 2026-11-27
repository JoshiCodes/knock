/** Short meaning of HTTP status codes, shown on hover. */
const TEXT: Record<number, string> = {
	100: 'Continue: send the body.',
	101: 'Switching protocols, e.g. to WebSocket.',
	200: 'OK.',
	201: 'Created: the resource was made; the Location header often points to it.',
	202: 'Accepted: queued for later processing.',
	204: 'No content: success without a body.',
	206: 'Partial content: a Range request was answered.',
	301: 'Moved permanently: use the Location URL from now on.',
	302: 'Found: temporary redirect to Location.',
	303: 'See other: fetch Location with GET.',
	304: 'Not modified: your cached copy is still valid (If-None-Match / If-Modified-Since).',
	307: 'Temporary redirect: repeat the same method at Location.',
	308: 'Permanent redirect: repeat the same method at Location.',
	400: 'Bad request: the server could not read the request. Check body, JSON and parameters.',
	401: 'Unauthorized: no or invalid credentials. The Auth tab shows what was sent.',
	403: 'Forbidden: the credentials were understood but lack permission (role, scope, audience).',
	404: 'Not found: wrong path, or the resource does not exist (some APIs answer 404 instead of 403).',
	405: 'Method not allowed: the path exists but not for this method; see the Allow header.',
	406: 'Not acceptable: the server cannot produce what the Accept header asks for.',
	408: 'Request timeout on the server side.',
	409: 'Conflict: the state does not allow this, e.g. a duplicate or a version mismatch.',
	410: 'Gone: removed for good.',
	412: 'Precondition failed: If-Match / If-Unmodified-Since did not hold.',
	413: 'Payload too large.',
	415: 'Unsupported media type: check Content-Type.',
	418: "I'm a teapot.",
	422: 'Unprocessable: the request was readable but fails validation; the body usually says which field.',
	425: 'Too early: retry later.',
	428: 'Precondition required: send If-Match or similar.',
	429: 'Too many requests: rate limited; see Retry-After.',
	431: 'Request headers too large: often too many or too big cookies.',
	451: 'Unavailable for legal reasons.',
	500: 'Internal server error: a bug or an unhandled case on the server; check its logs.',
	501: 'Not implemented.',
	502: 'Bad gateway: a proxy got an invalid answer from the server behind it.',
	503: 'Service unavailable: overloaded or in maintenance; see Retry-After.',
	504: 'Gateway timeout: a proxy waited too long for the server behind it.'
};

export function statusHint(code: number): string {
	return TEXT[code] ?? (code >= 500 ? 'Server error.' : code >= 400 ? 'Client error.' : code >= 300 ? 'Redirect.' : code >= 200 ? 'Success.' : '');
}

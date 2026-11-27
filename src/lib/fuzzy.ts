/**
 * Subsequence match with a score that prefers contiguous runs and word starts.
 * Returns null when not every query character occurs in order.
 */
export function fuzzy(query: string, text: string): { score: number; hits: number[] } | null {
	const q = query.toLowerCase().replace(/\s+/g, '');
	if (!q) return { score: 0, hits: [] };
	const s = text.toLowerCase();
	const hits: number[] = [];
	let score = 0;
	let qi = 0;
	let prev = -2;
	for (let i = 0; i < s.length && qi < q.length; i++) {
		if (s[i] !== q[qi]) continue;
		hits.push(i);
		const wordStart = i === 0 || /[\s/_\-.:]/.test(s[i - 1]);
		score += 1 + (i === prev + 1 ? 3 : 0) + (wordStart ? 2 : 0);
		prev = i;
		qi++;
	}
	if (qi < q.length) return null;
	// Shorter texts with the same hits rank higher.
	return { score: score - s.length * 0.01, hits };
}

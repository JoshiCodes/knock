import { parse, serialize } from './ast';

self.onmessage = (e: MessageEvent<{ id: number; text: string }>) => {
	const { id, text } = e.data;
	try {
		const tree = parse(text);
		(self as unknown as Worker).postMessage({ id, tree, pretty: serialize(tree, '  ') });
	} catch (err) {
		(self as unknown as Worker).postMessage({ id, error: String((err as Error).message) });
	}
};
